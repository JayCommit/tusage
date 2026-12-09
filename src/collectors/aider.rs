use crate::collectors::common::{self, canonical_provider, read_jsonl_line};
use crate::collectors::{parse_timestamp_str, parse_timestamp_value};
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if !path.is_file() {
        return Ok(events);
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if name.ends_with(".jsonl") {
        parse_analytics_jsonl(path, &mut events)?;
    } else if name.ends_with(".md") {
        parse_chat_history_md(path, &mut events)?;
    }
    Ok(events)
}

fn parse_analytics_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let fallback_ts = common::file_mtime_utc(path);

    for (idx, line) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line)? else {
            continue;
        };

        let props = v.get("properties").unwrap_or(&v);
        let input = props
            .get("prompt_tokens")
            .or_else(|| props.get("tokens_sent"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let output = props
            .get("completion_tokens")
            .or_else(|| props.get("tokens_received"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);

        if input.saturating_add(output) == 0 {
            continue;
        }

        let model = props
            .get("main_model")
            .or_else(|| props.get("model"))
            .and_then(|s| s.as_str())
            .unwrap_or("aider-model")
            .to_string();

        let explicit_ts = v
            .get("time")
            .or_else(|| v.get("timestamp"))
            .and_then(parse_timestamp_value);
        let timestamp = explicit_ts.unwrap_or(fallback_ts);

        let provider = canonical_provider("", &model, "aider");
        let cost = props
            .get("cost")
            .and_then(|x| x.as_f64())
            .map(CostEstimate::reported)
            .or_else(|| estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0));

        let ts_key = explicit_ts.map(format_timestamp).unwrap_or_default();
        let id = deterministic_id(&["aider-analytics", file_name, &idx.to_string(), &ts_key]);
        out.push(UsageEvent {
            id,
            timestamp,
            provider,
            source: "aider".to_string(),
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
            session_id: None,
            project: path.parent().map(|p| p.display().to_string()),
            title: None,
        });
    }
    Ok(())
}

fn parse_chat_history_md(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let mut current_ts = common::file_mtime_utc(path);
    let mut current_ts_key = String::new();
    let mut session_idx = 0usize;
    let mut user_buf = String::new();
    let mut asst_buf = String::new();

    let flush = |out: &mut Vec<UsageEvent>,
                 path: &Path,
                 sess_idx: usize,
                 ts: Timestamp,
                 ts_key: &str,
                 u_buf: &mut String,
                 a_buf: &mut String| {
        let input = count_tokens(u_buf.trim(), None);
        let output = count_tokens(a_buf.trim(), None);
        if input.saturating_add(output) > 0 {
            let id = deterministic_id(&[
                "aider-md",
                &path.display().to_string(),
                &sess_idx.to_string(),
                ts_key,
            ]);
            out.push(UsageEvent {
                id,
                timestamp: ts,
                provider: "aider".to_string(),
                source: "aider".to_string(),
                source_kind: SourceKind::LocalLog,
                model: "aider-chat".to_string(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: None,
                cost_is_fallback: false,
                accuracy: TokenAccuracy::Estimated,
                session_id: Some(format!("aider-{sess_idx}")),
                project: path.parent().map(|p| p.display().to_string()),
                title: None,
            });
        }
        u_buf.clear();
        a_buf.clear();
    };

    let mut in_user = false;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("# aider chat started at ") {
            flush(
                out,
                path,
                session_idx,
                current_ts,
                &current_ts_key,
                &mut user_buf,
                &mut asst_buf,
            );
            session_idx += 1;
            if let Some(ts) = parse_timestamp_str(rest) {
                current_ts = ts;
                current_ts_key = format_timestamp(ts);
            } else {
                current_ts_key.clear();
            }
            in_user = false;
        } else if line.starts_with("#### ") {
            in_user = true;
            user_buf.push_str(line.trim_start_matches("#### "));
            user_buf.push('\n');
        } else if line.starts_with("> ") && in_user {
            user_buf.push_str(line);
            user_buf.push('\n');
        } else {
            in_user = false;
            asst_buf.push_str(line);
            asst_buf.push('\n');
        }
    }
    flush(
        out,
        path,
        session_idx,
        current_ts,
        &current_ts_key,
        &mut user_buf,
        &mut asst_buf,
    );
    Ok(())
}
