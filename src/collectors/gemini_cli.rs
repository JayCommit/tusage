use crate::collectors::common::note_skipped_file;
use crate::collectors::{common, parse_timestamp_value};
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        parse_session_file(path, &mut events)?;
    } else if path.is_dir() {
        for p in common::walk_files_by_ext(path, &["json"], 8) {
            if let Err(err) = parse_session_file(&p, &mut events) {
                note_skipped_file(&p, &err);
            }
        }
    }
    Ok(events)
}

pub fn parse_session_file(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = common::read_to_string_capped(path, 64 * 1024 * 1024)?;
    let v: Value = serde_json::from_str(&raw)?;
    let fallback_ts = common::file_mtime_utc(path);

    let session_id = v
        .get("sessionId")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        });

    let messages = match v.get("messages").and_then(|m| m.as_array()) {
        Some(arr) => arr,
        None => return Ok(()),
    };

    for (idx, msg) in messages.iter().enumerate() {
        let model = msg
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("gemini-2.5-pro")
            .to_string();

        let timestamp = msg
            .get("timestamp")
            .and_then(parse_timestamp_value)
            .or_else(|| v.get("startTime").and_then(parse_timestamp_value))
            .unwrap_or(fallback_ts);

        let (input, output, cache_read, reasoning, accuracy) =
            if let Some(tok) = msg.get("tokens").and_then(|t| t.as_object()) {
                let i = tok.get("input").and_then(|x| x.as_u64()).unwrap_or(0);
                let o = tok.get("output").and_then(|x| x.as_u64()).unwrap_or(0);
                let c = tok.get("cached").and_then(|x| x.as_u64()).unwrap_or(0);
                let t = tok.get("thoughts").and_then(|x| x.as_u64()).unwrap_or(0);
                if i.saturating_add(o).saturating_add(c).saturating_add(t) == 0 {
                    continue;
                }
                let uncached_input = i.saturating_sub(c);
                (uncached_input, o, c, t, TokenAccuracy::Exact)
            } else {
                let text = msg.get("content").and_then(|c| c.as_str()).unwrap_or("");
                if text.is_empty() {
                    continue;
                }
                let est = count_tokens(text, Some(&model));
                let is_user = msg
                    .get("type")
                    .and_then(|s| s.as_str())
                    .map(|s| s.eq_ignore_ascii_case("user"))
                    .unwrap_or(false);
                if is_user {
                    (est, 0, 0, 0, TokenAccuracy::Estimated)
                } else {
                    (0, est, 0, 0, TokenAccuracy::Estimated)
                }
            };

        let msg_id = msg
            .get("id")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| idx.to_string());

        let id = deterministic_id(&["gemini-cli", session_id.as_deref().unwrap_or(""), &msg_id]);

        let cost =
            estimate_cost_with_provider("gemini", &model, input, output, cache_read, 0, reasoning);

        out.push(UsageEvent {
            id,
            timestamp,
            provider: "gemini".to_string(),
            source: "gemini-cli".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: 0,
            reasoning_tokens: reasoning,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy,
            session_id: session_id.clone(),
            project: v
                .get("projectHash")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string()),
            title: None,
        });
    }

    Ok(())
}
