use crate::collectors::common::{
    canonical_provider, note_skipped_file, open_sqlite_ro, parse_json_line, sqlite_table_exists,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use anyhow::Result;
use jiff::Timestamp;
use serde_json::Value;
use std::path::Path;
use walkdir::WalkDir;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "db" || ext == "sqlite" {
            if let Err(err) = parse_opencode_db(path, &mut events) {
                note_skipped_file(path, &err);
            }
        } else if ext == "json" {
            if let Err(err) = parse_message_json(path, &mut events) {
                note_skipped_file(path, &err);
            }
        }
    } else if path.is_dir() {
        for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == "opencode.db" {
                if let Err(err) = parse_opencode_db(p, &mut events) {
                    note_skipped_file(p, &err);
                }
            } else if p.extension().and_then(|s| s.to_str()) == Some("json") {
                let p_str = p.to_string_lossy();
                if p_str.contains("message") || name.starts_with("msg_") {
                    if let Err(err) = parse_message_json(p, &mut events) {
                        note_skipped_file(p, &err);
                    }
                }
            }
        }
    }
    Ok(events)
}

fn parse_message_value(v: &Value, fallback_id: &str) -> Option<UsageEvent> {
    let tokens = v.get("tokens").and_then(|t| t.as_object())?;
    let input = tokens.get("input").and_then(|x| x.as_u64()).unwrap_or(0);
    let output = tokens.get("output").and_then(|x| x.as_u64()).unwrap_or(0);
    let reasoning = tokens
        .get("reasoning")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_read = tokens
        .get("cache")
        .and_then(|c| c.get("read"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_write = tokens
        .get("cache")
        .and_then(|c| c.get("write"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);

    if input
        .saturating_add(output)
        .saturating_add(reasoning)
        .saturating_add(cache_read)
        .saturating_add(cache_write)
        == 0
    {
        return None;
    }

    let model = v
        .get("modelID")
        .or_else(|| v.get("model"))
        .and_then(|s| s.as_str())
        .unwrap_or("opencode-unknown")
        .to_string();
    let raw_provider = v
        .get("providerID")
        .or_else(|| v.get("provider"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    let provider = canonical_provider(raw_provider, &model, "opencode");

    let timestamp = v
        .pointer("/time/created")
        .or_else(|| v.pointer("/time/completed"))
        .or_else(|| v.get("createdAt"))
        .and_then(parse_timestamp_value)
        .unwrap_or_else(Timestamp::now);

    let msg_id = v.get("id").and_then(|s| s.as_str()).unwrap_or(fallback_id);
    let session_id = v
        .get("sessionID")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());
    let project = v
        .pointer("/path/root")
        .or_else(|| v.pointer("/path/cwd"))
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());

    let cost = v
        .get("cost")
        .and_then(|x| x.as_f64())
        .filter(|c| *c > 0.0)
        .map(CostEstimate::reported)
        .or_else(|| {
            estimate_cost_with_provider(
                &provider,
                &model,
                input,
                output,
                cache_read,
                cache_write,
                reasoning,
            )
        });

    let id = deterministic_id(&["opencode", session_id.as_deref().unwrap_or(""), msg_id]);

    Some(UsageEvent {
        id,
        timestamp,
        provider,
        source: "opencode".to_string(),
        source_kind: SourceKind::LocalLog,
        model,
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        reasoning_tokens: reasoning,
        cost_usd: cost.map(|cost| cost.usd),
        cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
        accuracy: TokenAccuracy::Exact,
        session_id,
        project,
        title: None,
    })
}

pub fn parse_message_json(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let fallback = path.file_stem().and_then(|s| s.to_str()).unwrap_or("msg");
    if let Some(ev) = parse_message_value(&v, fallback) {
        out.push(ev);
    }
    Ok(())
}

pub fn parse_opencode_db(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let conn = open_sqlite_ro(path)?;
    if !sqlite_table_exists(&conn, "message") {
        return Ok(());
    }

    let mut stmt = conn.prepare("SELECT id, data FROM message")?;
    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let data: String = row.get(1)?;
        Ok((id, data))
    })?;

    for r in rows {
        let r = r?;
        if let Some(v) = parse_json_line(path, &r.1) {
            if let Some(ev) = parse_message_value(&v, &r.0) {
                out.push(ev);
            }
        }
    }
    Ok(())
}
