use crate::collectors::common::{note_skipped_file, read_jsonl_line};
use crate::collectors::{common, parse_timestamp_value};
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use anyhow::Result;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        parse_jsonl_file(path, &mut events)?;
    } else if path.is_dir() {
        for p in common::walk_files_by_ext(path, &["jsonl"], 8) {
            if let Err(err) = parse_jsonl_file(&p, &mut events) {
                note_skipped_file(&p, &err);
            }
        }
    }
    Ok(events)
}

pub fn parse_jsonl_file(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let fallback_ts = common::file_mtime_utc(path);

    let mut by_key: HashMap<String, UsageEvent> = HashMap::new();

    for (line_idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, line_idx + 1, line_res)? else {
            continue;
        };

        let message = match v.get("message") {
            Some(m) => m,
            None => continue,
        };
        let usage = match message.get("usage") {
            Some(u) if u.is_object() => u,
            _ => continue,
        };

        let input = usage
            .get("input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let output = usage
            .get("output_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_read = usage
            .get("cache_read_input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_write = usage
            .get("cache_creation_input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);

        if input
            .saturating_add(output)
            .saturating_add(cache_read)
            .saturating_add(cache_write)
            == 0
        {
            continue;
        }

        let model = message
            .get("model")
            .and_then(|x| x.as_str())
            .unwrap_or("claude-unknown")
            .to_string();

        let timestamp = v
            .get("timestamp")
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);

        let session_id = v
            .get("sessionId")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string());
        let project = v.get("cwd").and_then(|x| x.as_str()).map(|s| s.to_string());

        let msg_id = message.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let req_id = v.get("requestId").and_then(|x| x.as_str()).unwrap_or("");
        let dedup_key = if !msg_id.is_empty() || !req_id.is_empty() {
            format!("claude-code:{req_id}:{msg_id}")
        } else {
            format!(
                "claude-code:{}:{}",
                path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                line_idx
            )
        };

        let id = deterministic_id(&[&dedup_key]);
        let cost = v
            .get("costUSD")
            .and_then(|x| x.as_f64())
            .map(CostEstimate::reported)
            .or_else(|| {
                estimate_cost_with_provider(
                    "claude",
                    &model,
                    input,
                    output,
                    cache_read,
                    cache_write,
                    0,
                )
            });

        let ev = UsageEvent {
            id,
            timestamp,
            provider: "claude".to_string(),
            source: "claude-code".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Exact,
            session_id,
            project,
            title: None,
        };

        match by_key.get(&dedup_key) {
            Some(existing) if existing.total_tokens() >= ev.total_tokens() => {}
            _ => {
                by_key.insert(dedup_key, ev);
            }
        }
    }

    out.extend(by_key.into_values());
    Ok(())
}
