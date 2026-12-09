use crate::collectors::common::{self, canonical_provider, note_skipped_file, parse_json_line};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use walkdir::WalkDir;

pub fn collect_path(path: &Path, source_label: &str) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        parse_ui_messages_file(path, source_label, &mut events)?;
    } else if path.is_dir() {
        for entry in WalkDir::new(path)
            .max_depth(3)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file() && p.file_name().and_then(|s| s.to_str()) == Some("ui_messages.json") {
                if let Err(err) = parse_ui_messages_file(p, source_label, &mut events) {
                    note_skipped_file(p, &err);
                }
            }
        }
    }
    Ok(events)
}

pub fn parse_ui_messages_file(
    path: &Path,
    source_label: &str,
    out: &mut Vec<UsageEvent>,
) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let arr = match serde_json::from_str::<Value>(&raw)? {
        Value::Array(a) => a,
        _ => return Ok(()),
    };

    let task_id = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("task")
        .to_string();
    let fallback_ts = common::file_mtime_utc(path);

    for (idx, msg) in arr.iter().enumerate() {
        if msg.get("say").and_then(|s| s.as_str()) != Some("api_req_started") {
            continue;
        }
        let Some(text) = msg.get("text").and_then(|s| s.as_str()) else {
            continue;
        };
        let Some(payload) = parse_json_line(path, text) else {
            continue;
        };

        let input = payload
            .get("tokensIn")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let output = payload
            .get("tokensOut")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_write = payload
            .get("cacheWrites")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_read = payload
            .get("cacheReads")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);

        if input
            .saturating_add(output)
            .saturating_add(cache_write)
            .saturating_add(cache_read)
            == 0
        {
            continue;
        }

        let model = payload
            .get("model")
            .or_else(|| payload.get("apiModelId"))
            .and_then(|s| s.as_str())
            .unwrap_or("cline-api")
            .to_string();

        let explicit_ts = msg.get("ts").and_then(parse_timestamp_value);
        let timestamp = explicit_ts.unwrap_or(fallback_ts);

        let provider = canonical_provider("", &model, source_label);
        let cost = payload
            .get("cost")
            .and_then(|x| x.as_f64())
            .map(CostEstimate::reported)
            .or_else(|| {
                estimate_cost_with_provider(
                    &provider,
                    &model,
                    input,
                    output,
                    cache_read,
                    cache_write,
                    0,
                )
            });

        let ts_key = explicit_ts.map(format_timestamp).unwrap_or_default();
        let id = deterministic_id(&[source_label, &task_id, &idx.to_string(), &ts_key]);

        out.push(UsageEvent {
            id,
            timestamp,
            provider,
            source: source_label.to_string(),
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
            session_id: Some(task_id.clone()),
            project: None,
            title: None,
        });
    }

    Ok(())
}
