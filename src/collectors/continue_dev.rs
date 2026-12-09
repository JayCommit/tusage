use crate::collectors::common::{
    self, canonical_provider, note_skipped_file, read_jsonl_line, walk_files_by_ext,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::Result;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    for p in walk_files_by_ext(path, &["jsonl", "json"], 3) {
        match p.extension().and_then(|s| s.to_str()) {
            Some("jsonl") => {
                if let Err(err) = parse_dev_data_jsonl(&p, &mut events) {
                    note_skipped_file(&p, &err);
                }
            }
            Some("json") if p.file_name().and_then(|s| s.to_str()) != Some("sessions.json") => {
                if let Err(err) = parse_session_json(&p, &mut events) {
                    note_skipped_file(&p, &err);
                }
            }
            _ => {}
        }
    }
    Ok(events)
}

fn parse_dev_data_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("dev");
    let fallback_ts = common::file_mtime_utc(path);

    for (idx, line) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line)? else {
            continue;
        };

        let input = v
            .get("promptTokens")
            .or_else(|| v.get("inputTokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let output = v
            .get("generatedTokens")
            .or_else(|| v.get("completionTokens"))
            .or_else(|| v.get("outputTokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);

        if input.saturating_add(output) == 0 {
            continue;
        }

        let model = v
            .get("model")
            .or_else(|| v.get("modelTitle"))
            .and_then(|s| s.as_str())
            .unwrap_or("continue-model")
            .to_string();
        let explicit_ts = v.get("timestamp").and_then(parse_timestamp_value);
        let timestamp = explicit_ts.unwrap_or(fallback_ts);
        let ts_key = explicit_ts.map(format_timestamp).unwrap_or_default();

        let id = deterministic_id(&["continue-dev", fname, &idx.to_string(), &ts_key]);
        let provider = canonical_provider("", &model, "continue-dev");
        let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);

        out.push(UsageEvent {
            id,
            timestamp,
            provider,
            source: "continue-dev".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Exact,
            session_id: v
                .get("sessionId")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string()),
            project: None,
            title: None,
        });
    }

    Ok(())
}

fn parse_session_json(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let Some(history) = v.get("history").and_then(|h| h.as_array()) else {
        return Ok(());
    };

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
    let title = v
        .get("title")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());

    for (idx, item) in history.iter().enumerate() {
        let Some(msg) = item.get("message") else {
            continue;
        };
        let role = msg.get("role").and_then(|s| s.as_str()).unwrap_or("");
        let content = msg.get("content").and_then(|s| s.as_str()).unwrap_or("");
        if content.trim().is_empty() {
            continue;
        }

        let model = item
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("continue-chat")
            .to_string();
        let tokens = count_tokens(content, Some(&model));
        let (input, output) = if role == "user" {
            (tokens, 0)
        } else {
            (0, tokens)
        };
        let id = deterministic_id(&[
            "continue-session",
            session_id.as_deref().unwrap_or(""),
            &idx.to_string(),
        ]);
        let provider = canonical_provider("", &model, "continue-dev");
        let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);

        out.push(UsageEvent {
            id,
            timestamp: fallback_ts,
            provider,
            source: "continue-dev".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Estimated,
            session_id: session_id.clone(),
            project: v
                .get("workspaceDirectory")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string()),
            title: title.clone(),
        });
    }

    Ok(())
}
