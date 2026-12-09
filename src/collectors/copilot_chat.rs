use crate::collectors::common::{
    canonical_provider, extract_json_text, note_skipped_file, read_jsonl_line,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use walkdir::WalkDir;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if path.is_file() {
        dispatch_file(path, &mut events)?;
    } else if path.is_dir() {
        for entry in WalkDir::new(path)
            .max_depth(3)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if ext != "json" && ext != "jsonl" {
                continue;
            }
            let parent_name = p
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if parent_name == "chatSessions"
                || parent_name == "emptyWindowChatSessions"
                || parent_name == "chatEditingSessions"
            {
                if let Err(err) = dispatch_file(p, &mut events) {
                    note_skipped_file(p, &err);
                }
            }
        }
    }
    Ok(events)
}

fn dispatch_file(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext == "jsonl" {
        parse_chat_session_jsonl(path, out)
    } else {
        parse_chat_session_json(path, out)
    }
}

fn push_copilot_request(
    req: &Value,
    session_id: &Option<String>,
    fallback_ts: Timestamp,
    idx: usize,
    out: &mut Vec<UsageEvent>,
) {
    let model = req
        .get("modelId")
        .or_else(|| req.pointer("/result/metadata/modelId"))
        .or_else(|| req.pointer("/result/details"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("copilot-chat")
        .to_string();

    let timestamp = req
        .get("timestamp")
        .and_then(parse_timestamp_value)
        .unwrap_or(fallback_ts);

    let exact_in = req
        .pointer("/result/metadata/promptTokens")
        .or_else(|| req.pointer("/result/usage/promptTokens"))
        .or_else(|| req.pointer("/usage/prompt_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let exact_out = req
        .pointer("/result/metadata/outputTokens")
        .or_else(|| req.pointer("/result/usage/outputTokens"))
        .or_else(|| req.pointer("/usage/completion_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);

    let (input, output, accuracy) = if exact_in.saturating_add(exact_out) > 0 {
        (exact_in, exact_out, TokenAccuracy::Exact)
    } else {
        let prompt_text = req
            .pointer("/message/text")
            .or_else(|| req.get("message"))
            .map(extract_json_text)
            .unwrap_or_default();
        let resp_text = req
            .get("response")
            .map(extract_json_text)
            .unwrap_or_default();
        let i = count_tokens(prompt_text.trim(), Some(&model));
        let o = count_tokens(resp_text.trim(), Some(&model));
        if i.saturating_add(o) == 0 {
            return;
        }
        (i, o, TokenAccuracy::Estimated)
    };

    let req_id = req
        .get("requestId")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| idx.to_string());

    let id = deterministic_id(&["copilot-chat", session_id.as_deref().unwrap_or(""), &req_id]);

    let provider = canonical_provider("copilot", &model, "copilot");

    let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);
    out.push(UsageEvent {
        id,
        timestamp,
        provider,
        source: "copilot-chat".to_string(),
        source_kind: SourceKind::LocalLog,
        model: model.clone(),
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        cost_usd: cost.map(|cost| cost.usd),
        cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
        accuracy,
        session_id: session_id.clone(),
        project: None,
        title: None,
    });
}

pub fn parse_chat_session_json(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let requests = match v.get("requests").and_then(|r| r.as_array()) {
        Some(r) => r,
        None => return Ok(()),
    };

    let session_id = v
        .get("sessionId")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        });
    let fallback_ts = v
        .get("creationDate")
        .and_then(parse_timestamp_value)
        .unwrap_or_else(Timestamp::now);

    for (idx, req) in requests.iter().enumerate() {
        push_copilot_request(req, &session_id, fallback_ts, idx, out);
    }

    Ok(())
}

pub fn parse_chat_session_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let mut fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    let mut req_idx = 0usize;

    for (idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line_res)? else {
            continue;
        };

        let root = v.get("v").unwrap_or(&v);
        if let Some(sid) = root.get("sessionId").and_then(|s| s.as_str()) {
            session_id = Some(sid.to_string());
        }
        if let Some(ts) = root.get("creationDate").and_then(parse_timestamp_value) {
            fallback_ts = ts;
        }

        if let Some(reqs) = root.get("requests").and_then(|r| r.as_array()) {
            for r in reqs {
                push_copilot_request(r, &session_id, fallback_ts, req_idx, out);
                req_idx += 1;
            }
            continue;
        }

        let key_is_requests = v
            .get("k")
            .and_then(|k| k.as_array())
            .and_then(|a| a.first())
            .and_then(|s| s.as_str())
            == Some("requests");
        if key_is_requests {
            if let Some(arr) = v.get("v").and_then(|x| x.as_array()) {
                for r in arr {
                    push_copilot_request(r, &session_id, fallback_ts, req_idx, out);
                    req_idx += 1;
                }
            } else if let Some(obj) = v.get("v").filter(|x| x.is_object()) {
                if obj.get("message").is_some() || obj.get("result").is_some() {
                    push_copilot_request(obj, &session_id, fallback_ts, req_idx, out);
                    req_idx += 1;
                }
            }
        }
    }

    Ok(())
}
