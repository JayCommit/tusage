use crate::collectors::common::{self, note_skipped_file};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::{Context, Result};
use jiff::Timestamp;
use serde_json::Value;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

const MAX_ZIP_ENTRIES: usize = 10_000;
const MAX_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Auto,
    ChatGpt,
    ClaudeWeb,
    Grok,
    GeminiTakeout,
}

impl std::str::FromStr for ExportFormat {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "auto" => Ok(ExportFormat::Auto),
            "chatgpt" | "openai" => Ok(ExportFormat::ChatGpt),
            "claude" | "claude-web" | "claude.ai" => Ok(ExportFormat::ClaudeWeb),
            "grok" | "xai" => Ok(ExportFormat::Grok),
            "gemini" | "gemini-takeout" | "takeout" => Ok(ExportFormat::GeminiTakeout),
            other => anyhow::bail!(
                "Unknown export format '{}'. Expected: auto, chatgpt, claude-web, grok, gemini-takeout",
                other
            ),
        }
    }
}

pub fn import_export(path: &Path, format: ExportFormat) -> Result<(String, Vec<UsageEvent>)> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "zip" {
        import_zip(path, format)
    } else {
        let fallback_ts = common::file_mtime_utc(path);
        let raw = common::read_to_string_capped(path, MAX_ARCHIVE_BYTES)
            .inspect_err(|err| note_skipped_file(path, err))
            .with_context(|| format!("Failed to read {}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .inspect_err(|err| note_skipped_file(path, err))
            .with_context(|| format!("Failed to parse JSON in {}", path.display()))?;
        dispatch_json(&val, format, fallback_ts)
    }
}

fn import_zip(path: &Path, format: ExportFormat) -> Result<(String, Vec<UsageEvent>)> {
    let fallback_ts = common::file_mtime_utc(path);
    let file = File::open(path)
        .inspect_err(|err| note_skipped_file(path, err))
        .with_context(|| format!("Failed to open {}", path.display()))?;
    let mut archive = ZipArchive::new(file).inspect_err(|err| note_skipped_file(path, err))?;

    let mut all_events = Vec::new();
    let mut detected_source = String::from("export-zip");
    let mut total_bytes_read: u64 = 0;

    let entry_count = archive.len().min(MAX_ZIP_ENTRIES);
    for i in 0..entry_count {
        let entry = match archive.by_index(i) {
            Ok(entry) => entry,
            Err(err) => {
                note_skipped_file(path, &format_args!("ZIP entry {i}: {err}"));
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let entry_name = match entry.name() {
            Ok(name) => name.to_string(),
            Err(err) => {
                note_skipped_file(path, &format_args!("ZIP entry {i}: {err}"));
                continue;
            }
        };
        let name = entry_name.to_lowercase();
        if !name.ends_with(".json") {
            continue;
        }
        let is_candidate = name.ends_with("conversations.json")
            || name.contains("grok")
            || name.contains("myactivity")
            || name.contains("gemini")
            || format != ExportFormat::Auto;

        if !is_candidate {
            continue;
        }

        if entry.size() > MAX_ENTRY_BYTES {
            note_skipped_file(
                path,
                &format_args!("{entry_name}: exceeds ZIP entry size limit"),
            );
            continue;
        }
        let remaining = MAX_ARCHIVE_BYTES.saturating_sub(total_bytes_read);
        if remaining == 0 {
            break;
        }
        let limit = MAX_ENTRY_BYTES.min(remaining);
        let mut raw = Vec::new();
        if let Err(err) = entry.take(limit + 1).read_to_end(&mut raw) {
            note_skipped_file(path, &format_args!("{entry_name}: {err}"));
            continue;
        }
        total_bytes_read = total_bytes_read.saturating_add(raw.len() as u64);
        if raw.len() as u64 > limit {
            note_skipped_file(path, &format_args!("{entry_name}: exceeds ZIP size limit"));
            continue;
        }

        match serde_json::from_slice::<Value>(&raw) {
            Ok(val) => {
                if let Ok((src, evs)) = dispatch_json(&val, format, fallback_ts) {
                    if !evs.is_empty() {
                        detected_source = src;
                        all_events.extend(evs);
                    }
                }
            }
            Err(err) => note_skipped_file(path, &format_args!("{entry_name}: {err}")),
        }
    }

    if all_events.is_empty() {
        anyhow::bail!(
            "No recognized AI export JSON was found inside ZIP archive {}",
            path.display()
        );
    }

    Ok((detected_source, all_events))
}

fn dispatch_json(
    val: &Value,
    format: ExportFormat,
    fallback_ts: Timestamp,
) -> Result<(String, Vec<UsageEvent>)> {
    let resolved = match format {
        ExportFormat::Auto => detect_format(val)?,
        other => other,
    };

    match resolved {
        ExportFormat::ChatGpt => Ok((
            "chatgpt-export".to_string(),
            parse_chatgpt_with_fallback(val, fallback_ts)?,
        )),
        ExportFormat::ClaudeWeb => Ok((
            "claude-web-export".to_string(),
            parse_claude_web_with_fallback(val, fallback_ts)?,
        )),
        ExportFormat::Grok => Ok((
            "grok-export".to_string(),
            parse_grok_with_fallback(val, fallback_ts)?,
        )),
        ExportFormat::GeminiTakeout => Ok((
            "gemini-takeout".to_string(),
            parse_gemini_takeout_with_fallback(val, fallback_ts)?,
        )),
        ExportFormat::Auto => unreachable!(),
    }
}

fn detect_format(val: &Value) -> Result<ExportFormat> {
    if let Some(arr) = val.as_array() {
        for item in arr.iter().filter(|v| v.is_object()).take(10) {
            if item.get("mapping").is_some() {
                return Ok(ExportFormat::ChatGpt);
            }
            if item.get("chat_messages").is_some() {
                return Ok(ExportFormat::ClaudeWeb);
            }
            if item.get("conversation").is_some() && item.get("responses").is_some() {
                return Ok(ExportFormat::Grok);
            }
            if item.get("header").is_some()
                || item.get("safeHtmlItem").is_some()
                || item.get("products").is_some()
            {
                return Ok(ExportFormat::GeminiTakeout);
            }
        }
    } else if let Some(obj) = val.as_object() {
        if obj.contains_key("conversations") {
            return Ok(ExportFormat::Grok);
        }
        if obj.contains_key("mapping") {
            return Ok(ExportFormat::ChatGpt);
        }
        if obj.contains_key("chat_messages") {
            return Ok(ExportFormat::ClaudeWeb);
        }
    }
    anyhow::bail!(
        "Could not auto-detect export format. Pass --format chatgpt|claude-web|grok|gemini-takeout"
    )
}

pub fn parse_chatgpt(val: &Value) -> Result<Vec<UsageEvent>> {
    parse_chatgpt_with_fallback(val, Timestamp::now())
}

fn parse_chatgpt_with_fallback(val: &Value, fallback_ts: Timestamp) -> Result<Vec<UsageEvent>> {
    let conversations: Vec<&Value> = if let Some(arr) = val.as_array() {
        arr.iter().collect()
    } else {
        vec![val]
    };

    let mut events = Vec::new();

    for conv in conversations {
        let conv_id = conv
            .get("id")
            .or_else(|| conv.get("conversation_id"))
            .and_then(|s| s.as_str())
            .unwrap_or("unknown");
        let title = conv
            .get("title")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        let default_model = conv
            .get("default_model_slug")
            .and_then(|s| s.as_str())
            .unwrap_or("gpt-4o");
        let conv_ts = conv
            .get("create_time")
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);

        let mapping = match conv.get("mapping").and_then(|m| m.as_object()) {
            Some(m) => m,
            None => continue,
        };

        for (node_id, node) in mapping {
            let msg = match node.get("message") {
                Some(m) if m.is_object() => m,
                _ => continue,
            };
            let role = msg
                .pointer("/author/role")
                .and_then(|s| s.as_str())
                .unwrap_or("");
            if role != "user" && role != "assistant" {
                continue;
            }

            let text = msg
                .get("content")
                .map(common::extract_json_text)
                .unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }

            let model = msg
                .pointer("/metadata/model_slug")
                .and_then(|s| s.as_str())
                .unwrap_or(default_model)
                .to_string();

            let timestamp = msg
                .get("create_time")
                .and_then(parse_timestamp_value)
                .unwrap_or(conv_ts);

            let tokens = count_tokens(&text, Some(&model));
            if tokens == 0 {
                continue;
            }

            let (input, output) = if role == "user" {
                (tokens, 0)
            } else {
                (0, tokens)
            };

            let msg_id = msg.get("id").and_then(|s| s.as_str()).unwrap_or(node_id);
            let id = deterministic_id(&["chatgpt-export", conv_id, msg_id]);
            let cost = estimate_cost_with_provider("openai", &model, input, output, 0, 0, 0);

            events.push(UsageEvent {
                id,
                timestamp,
                provider: "openai".to_string(),
                source: "chatgpt-export".to_string(),
                source_kind: SourceKind::Export,
                model,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Estimated,
                session_id: Some(conv_id.to_string()),
                project: None,
                title: title.clone(),
            });
        }
    }

    Ok(events)
}

pub fn parse_claude_web(val: &Value) -> Result<Vec<UsageEvent>> {
    parse_claude_web_with_fallback(val, Timestamp::now())
}

fn parse_claude_web_with_fallback(val: &Value, fallback_ts: Timestamp) -> Result<Vec<UsageEvent>> {
    let conversations: Vec<&Value> = if let Some(arr) = val.as_array() {
        arr.iter().collect()
    } else {
        vec![val]
    };

    let mut events = Vec::new();

    for conv in conversations {
        let conv_id = conv
            .get("uuid")
            .and_then(|s| s.as_str())
            .unwrap_or("unknown");
        let title = conv
            .get("name")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let conv_ts = conv
            .get("created_at")
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);

        let msgs = match conv.get("chat_messages").and_then(|m| m.as_array()) {
            Some(m) => m,
            None => continue,
        };

        for (idx, msg) in msgs.iter().enumerate() {
            let sender = msg.get("sender").and_then(|s| s.as_str()).unwrap_or("");
            let mut text = msg
                .get("text")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();

            if text.trim().is_empty() {
                if let Some(content) = msg.get("content").and_then(|c| c.as_array()) {
                    for block in content {
                        if let Some(t) = block.get("text").and_then(|s| s.as_str()) {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(t);
                        }
                    }
                }
            }
            if text.trim().is_empty() {
                continue;
            }

            let model = msg
                .get("model")
                .and_then(|s| s.as_str())
                .unwrap_or("claude-3-5-sonnet")
                .to_string();

            let timestamp = msg
                .get("created_at")
                .and_then(parse_timestamp_value)
                .unwrap_or(conv_ts);

            let tokens = count_tokens(&text, Some(&model));
            let (input, output) =
                if sender.eq_ignore_ascii_case("human") || sender.eq_ignore_ascii_case("user") {
                    (tokens, 0)
                } else {
                    (0, tokens)
                };

            let msg_id = msg
                .get("uuid")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| idx.to_string());
            let id = deterministic_id(&["claude-web-export", conv_id, &msg_id]);
            let cost = estimate_cost_with_provider("claude", &model, input, output, 0, 0, 0);

            events.push(UsageEvent {
                id,
                timestamp,
                provider: "claude".to_string(),
                source: "claude-web-export".to_string(),
                source_kind: SourceKind::Export,
                model,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Estimated,
                session_id: Some(conv_id.to_string()),
                project: None,
                title: title.clone(),
            });
        }
    }

    Ok(events)
}

fn parse_grok_timestamp(ct: &Value) -> Option<Timestamp> {
    ct.pointer("/$date/$numberLong")
        .and_then(|n| {
            n.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| n.as_f64())
        })
        .and_then(crate::collectors::parse_unix_timestamp)
        .or_else(|| ct.get("$date").and_then(parse_timestamp_value))
        .or_else(|| parse_timestamp_value(ct))
}

pub fn parse_grok(val: &Value) -> Result<Vec<UsageEvent>> {
    parse_grok_with_fallback(val, Timestamp::now())
}

fn parse_grok_with_fallback(val: &Value, fallback_ts: Timestamp) -> Result<Vec<UsageEvent>> {
    let items: Vec<&Value> = if let Some(arr) = val.get("conversations").and_then(|c| c.as_array())
    {
        arr.iter().collect()
    } else if let Some(arr) = val.as_array() {
        arr.iter().collect()
    } else {
        vec![val]
    };

    let mut events = Vec::new();

    for (conv_idx, item) in items.iter().enumerate() {
        let conv_meta = item.get("conversation").unwrap_or(item);
        let conv_id = conv_meta
            .get("id")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("grok-conv-{conv_idx}"));
        let title = conv_meta
            .get("title")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        let conv_ts = conv_meta
            .get("create_time")
            .and_then(parse_grok_timestamp)
            .unwrap_or(fallback_ts);

        let responses = match item
            .get("responses")
            .or_else(|| item.get("messages"))
            .and_then(|r| r.as_array())
        {
            Some(r) => r,
            None => continue,
        };

        for (idx, resp_wrapper) in responses.iter().enumerate() {
            let resp = resp_wrapper.get("response").unwrap_or(resp_wrapper);
            let message = resp
                .get("message")
                .or_else(|| resp.get("text"))
                .and_then(|s| s.as_str())
                .unwrap_or("");
            if message.trim().is_empty() {
                continue;
            }

            let sender = resp
                .get("sender")
                .or_else(|| resp.get("role"))
                .and_then(|s| s.as_str())
                .unwrap_or("assistant");
            let model = resp
                .get("model")
                .and_then(|s| s.as_str())
                .unwrap_or("grok-3")
                .to_string();

            let timestamp = resp
                .get("create_time")
                .and_then(parse_grok_timestamp)
                .unwrap_or(conv_ts);

            let tokens = count_tokens(message, Some(&model));
            let is_user =
                sender.eq_ignore_ascii_case("human") || sender.eq_ignore_ascii_case("user");
            let (input, output) = if is_user { (tokens, 0) } else { (0, tokens) };

            let resp_id = resp
                .get("_id")
                .or_else(|| resp.get("id"))
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| idx.to_string());

            let id = deterministic_id(&["grok-export", &conv_id, &resp_id]);
            let cost = estimate_cost_with_provider("grok", &model, input, output, 0, 0, 0);

            events.push(UsageEvent {
                id,
                timestamp,
                provider: "grok".to_string(),
                source: "grok-export".to_string(),
                source_kind: SourceKind::Export,
                model,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Estimated,
                session_id: Some(conv_id.clone()),
                project: None,
                title: title.clone(),
            });
        }
    }

    Ok(events)
}

pub fn parse_gemini_takeout(val: &Value) -> Result<Vec<UsageEvent>> {
    parse_gemini_takeout_with_fallback(val, Timestamp::now())
}

fn parse_gemini_takeout_with_fallback(
    val: &Value,
    fallback_ts: Timestamp,
) -> Result<Vec<UsageEvent>> {
    let entries = match val.as_array() {
        Some(a) => a,
        None => return Ok(Vec::new()),
    };

    let mut events = Vec::new();

    for (idx, item) in entries.iter().enumerate() {
        let title_raw = item.get("title").and_then(|s| s.as_str()).unwrap_or("");
        let prompt_text = title_raw
            .strip_prefix("Prompted ")
            .unwrap_or(title_raw)
            .trim();

        let mut response_text = String::new();
        if let Some(html_items) = item.get("safeHtmlItem").and_then(|a| a.as_array()) {
            for h in html_items {
                if let Some(html) = h.get("html").and_then(|s| s.as_str()) {
                    if !response_text.is_empty() {
                        response_text.push('\n');
                    }
                    response_text.push_str(&strip_html_tags(html));
                }
            }
        }
        if response_text.is_empty() {
            if let Some(resp) = item.get("response").and_then(|s| s.as_str()) {
                response_text.push_str(resp);
            }
        }

        if prompt_text.is_empty() && response_text.is_empty() {
            continue;
        }

        let timestamp = item
            .get("time")
            .or_else(|| item.get("timestamp"))
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);

        let model = item
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("gemini-2.5-pro")
            .to_string();

        let input = count_tokens(prompt_text, Some(&model));
        let output = count_tokens(&response_text, Some(&model));
        if input.saturating_add(output) == 0 {
            continue;
        }

        let id = deterministic_id(&[
            "gemini-takeout",
            &format_timestamp(timestamp),
            &idx.to_string(),
            prompt_text,
        ]);
        let cost = estimate_cost_with_provider("gemini", &model, input, output, 0, 0, 0);

        events.push(UsageEvent {
            id,
            timestamp,
            provider: "gemini".to_string(),
            source: "gemini-takeout".to_string(),
            source_kind: SourceKind::Export,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Estimated,
            session_id: None,
            project: None,
            title: None,
        });
    }

    Ok(events)
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}
