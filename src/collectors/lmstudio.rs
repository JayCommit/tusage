use crate::collectors::common::note_skipped_file;
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use serde_json::Value;
use std::path::Path;
use walkdir::WalkDir;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        parse_conversation_file(path, &mut events)?;
    } else if path.is_dir() {
        for entry in WalkDir::new(path)
            .max_depth(3)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("json") {
                if let Err(err) = parse_conversation_file(p, &mut events) {
                    note_skipped_file(p, &err);
                }
            }
        }
    }
    Ok(events)
}

pub fn parse_conversation_file(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let messages = match v.get("messages").and_then(|m| m.as_array()) {
        Some(m) => m,
        None => return Ok(()),
    };

    let conv_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("lmstudio")
        .to_string();
    let title = v
        .get("name")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string());
    let conv_ts = v
        .get("createdAt")
        .and_then(parse_timestamp_value)
        .unwrap_or_else(Timestamp::now);

    for (idx, msg) in messages.iter().enumerate() {
        let version = msg
            .get("versions")
            .and_then(|vs| vs.as_array())
            .and_then(|vs| vs.last())
            .unwrap_or(msg);

        let role = version
            .get("role")
            .and_then(|s| s.as_str())
            .unwrap_or("assistant");
        let model = version
            .pointer("/senderInfo/senderName")
            .or_else(|| version.get("model"))
            .and_then(|s| s.as_str())
            .unwrap_or("local-llm")
            .to_string();

        let prompt_tok = version
            .pointer("/stats/promptTokensCount")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let pred_tok = version
            .pointer("/stats/predictedTokensCount")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);

        let (input, output, accuracy) = if prompt_tok.saturating_add(pred_tok) > 0 {
            (prompt_tok, pred_tok, TokenAccuracy::Exact)
        } else {
            let mut text = String::new();
            if let Some(steps) = version.get("steps").and_then(|s| s.as_array()) {
                for step in steps {
                    if let Some(content) = step.get("content").and_then(|c| c.as_array()) {
                        for block in content {
                            if let Some(t) = block.get("text").and_then(|s| s.as_str()) {
                                text.push_str(t);
                                text.push('\n');
                            }
                        }
                    }
                }
            } else if let Some(content) = version.get("content").and_then(|c| c.as_array()) {
                for block in content {
                    if let Some(t) = block.get("text").and_then(|s| s.as_str()) {
                        text.push_str(t);
                        text.push('\n');
                    }
                }
            }
            let est = count_tokens(text.trim(), Some(&model));
            if est == 0 {
                continue;
            }
            if role == "user" {
                (est, 0, TokenAccuracy::Estimated)
            } else {
                (0, est, TokenAccuracy::Estimated)
            }
        };

        let id = deterministic_id(&["lmstudio", &conv_id, &idx.to_string()]);
        out.push(UsageEvent {
            id,
            timestamp: conv_ts,
            provider: "local".to_string(),
            source: "lmstudio".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: Some(0.0),
            cost_is_fallback: false,
            accuracy,
            session_id: Some(conv_id.clone()),
            project: None,
            title: title.clone(),
        });
    }

    Ok(())
}
