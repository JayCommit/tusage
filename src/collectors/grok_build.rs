use crate::collectors::common::{
    self, extract_json_text, note_skipped_file, open_sqlite_ro, read_jsonl_line,
    split_inclusive_tokens, sqlite_val_to_string, walk_files_by_ext,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Default)]
struct GrokSessionMeta {
    session_id: String,
    project: Option<String>,
    model: String,
    timestamp: Timestamp,
    title: Option<String>,
}

pub fn collect_grok_build(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();

    if path.is_file() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let session_dir = path.parent().unwrap_or(path);
        let summary_path = if name == "summary.json" {
            path.to_path_buf()
        } else {
            session_dir.join("summary.json")
        };
        let (meta, summary) = read_session_meta(session_dir, &summary_path);
        if name == "summary.json" {
            if let Some(summary) = summary {
                push_grok_usage(&summary, &meta, &mut events);
            }
        } else if name == "updates.jsonl" {
            if let Err(err) = parse_grok_updates_jsonl(path, &meta, &mut events) {
                note_skipped_file(path, &err);
            }
        } else if name == "usage.json" {
            if let Err(err) = parse_grok_usage_or_summary(path, &meta, &mut events) {
                note_skipped_file(path, &err);
            }
        } else if name == "chat_history.jsonl" {
            if let Err(err) = parse_grok_chat_history_jsonl(path, &meta, &mut events) {
                note_skipped_file(path, &err);
            }
        } else if name.ends_with(".jsonl") {
            if let Err(err) = parse_grok_updates_jsonl(path, &meta, &mut events) {
                note_skipped_file(path, &err);
            }
        }
        return Ok(events);
    }

    let mut session_dirs: HashSet<PathBuf> = HashSet::new();
    for entry in WalkDir::new(path)
        .max_depth(6)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if matches!(
            name,
            "updates.jsonl" | "usage.json" | "chat_history.jsonl" | "summary.json"
        ) {
            if let Some(dir) = p.parent() {
                session_dirs.insert(dir.to_path_buf());
            }
        }
    }

    let mut dirs_sorted: Vec<PathBuf> = session_dirs.into_iter().collect();
    dirs_sorted.sort();

    for dir in dirs_sorted {
        let (meta, summary) = read_session_meta(&dir, &dir.join("summary.json"));
        let before = events.len();

        let updates = dir.join("updates.jsonl");
        if updates.is_file() {
            if let Err(err) = parse_grok_updates_jsonl(&updates, &meta, &mut events) {
                note_skipped_file(&updates, &err);
            }
        }

        if events.len() == before {
            let usage_json = dir.join("usage.json");
            if usage_json.is_file() {
                if let Err(err) = parse_grok_usage_or_summary(&usage_json, &meta, &mut events) {
                    note_skipped_file(&usage_json, &err);
                }
            }
        }

        if events.len() == before {
            if let Some(summary) = summary {
                push_grok_usage(&summary, &meta, &mut events);
            }
        }

        if events.len() == before {
            let chat_hist = dir.join("chat_history.jsonl");
            if chat_hist.is_file() {
                if let Err(err) = parse_grok_chat_history_jsonl(&chat_hist, &meta, &mut events) {
                    note_skipped_file(&chat_hist, &err);
                }
            }
        }
    }

    Ok(events)
}

fn read_session_meta(session_dir: &Path, summary_path: &Path) -> (GrokSessionMeta, Option<Value>) {
    let mut meta = GrokSessionMeta {
        session_id: session_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("grok-session")
            .to_string(),
        project: session_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.to_string()),
        model: "grok-build".to_string(),
        timestamp: session_dir
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|time| Timestamp::try_from(time).ok())
            .unwrap_or_else(Timestamp::now),
        title: None,
    };

    let summary = match std::fs::read_to_string(summary_path) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .inspect_err(|err| note_skipped_file(summary_path, err))
            .ok(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            note_skipped_file(summary_path, &err);
            None
        }
    };
    if let Some(v) = &summary {
        if let Some(id) = v
            .pointer("/info/id")
            .or_else(|| v.get("sessionId"))
            .or_else(|| v.get("id"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            meta.session_id = id.to_string();
        }
        if let Some(cwd) = v
            .pointer("/info/cwd")
            .or_else(|| v.get("cwd"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            meta.project = Some(cwd.to_string());
        }
        if let Some(m) = v
            .get("current_model_id")
            .or_else(|| v.get("model_id"))
            .or_else(|| v.get("model"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            meta.model = m.to_string();
        }
        if let Some(ts) = v
            .get("updated_at")
            .or_else(|| v.get("created_at"))
            .or_else(|| v.get("updatedAt"))
            .or_else(|| v.get("createdAt"))
            .and_then(parse_timestamp_value)
        {
            meta.timestamp = ts;
        }
        if let Some(t) = v
            .get("generated_title")
            .or_else(|| v.get("session_summary"))
            .or_else(|| v.get("title"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            meta.title = Some(t.chars().take(100).collect());
        }
    }

    (meta, summary)
}

fn parse_grok_chat_history_jsonl(
    path: &Path,
    meta: &GrokSessionMeta,
    out: &mut Vec<UsageEvent>,
) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let file_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or(meta.timestamp);

    for (idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line_res)? else {
            continue;
        };

        let msg_type = v
            .get("type")
            .or_else(|| v.get("role"))
            .or_else(|| v.pointer("/message/role"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_lowercase();

        if msg_type == "system" {
            continue;
        }

        let model = v
            .get("model")
            .or_else(|| v.get("model_id"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&meta.model)
            .to_string();

        let explicit_ts = v
            .get("timestamp")
            .or_else(|| v.get("created_at"))
            .and_then(parse_timestamp_value);
        let ts = explicit_ts.unwrap_or(file_ts);

        if let Some(u) = v
            .get("usage")
            .or_else(|| v.get("token_usage"))
            .filter(|x| x.is_object())
        {
            if let Some(ev) = build_grok_event(
                "grok-build",
                &model,
                u,
                ts,
                explicit_ts,
                Some(&meta.session_id),
                meta.project.as_deref(),
                idx,
            ) {
                out.push(ev);
                continue;
            }
        }

        let text = v
            .get("content")
            .or_else(|| v.get("text"))
            .or_else(|| v.get("message"))
            .or_else(|| v.get("output"))
            .map(extract_json_text)
            .unwrap_or_default();

        if text.trim().is_empty() {
            continue;
        }

        let tokens = count_tokens(&text, Some(&model));
        if tokens == 0 {
            continue;
        }

        let is_input = msg_type.contains("user")
            || msg_type.contains("human")
            || msg_type.contains("tool_result");
        let (input, output) = if is_input { (tokens, 0) } else { (0, tokens) };

        let id = deterministic_id(&["grok-build-chat-v4", &meta.session_id, &idx.to_string()]);
        let cost = estimate_cost_with_provider("grok", &model, input, output, 0, 0, 0);
        out.push(UsageEvent {
            id,
            timestamp: ts,
            provider: "grok".to_string(),
            source: "grok-build".to_string(),
            source_kind: SourceKind::LocalLog,
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Estimated,
            session_id: Some(meta.session_id.clone()),
            project: meta.project.clone(),
            title: meta.title.clone(),
        });
    }

    Ok(())
}

pub fn collect_grok_bot(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();

    for file in walk_files_by_ext(path, &["jsonl", "json", "db", "sqlite"], 5) {
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name.contains("gate")
            || name.contains("config")
            || name.contains("settings")
            || name.contains("auth")
            || name.contains("credentials")
        {
            continue;
        }
        let ext = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "jsonl" {
            if let Err(err) = parse_grok_bot_jsonl(&file, &mut events) {
                note_skipped_file(&file, &err);
            }
        } else if ext == "json" {
            if let Err(err) = parse_grok_bot_json(&file, &mut events) {
                note_skipped_file(&file, &err);
            }
        } else if ext == "db" || ext == "sqlite" {
            if let Err(err) = parse_grok_bot_sqlite(&file, &mut events) {
                note_skipped_file(&file, &err);
            }
        }
    }

    Ok(events)
}

fn parse_grok_updates_jsonl(
    path: &Path,
    meta: &GrokSessionMeta,
    out: &mut Vec<UsageEvent>,
) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    for (line_idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, line_idx + 1, line_res)? else {
            continue;
        };

        let update = v.get("update").unwrap_or(&v);
        let session_update = update
            .get("sessionUpdate")
            .or_else(|| v.get("sessionUpdate"))
            .or_else(|| v.get("type"))
            .and_then(|s| s.as_str())
            .unwrap_or("");

        let has_model_usage =
            update.get("modelUsage").is_some() || update.pointer("/usage/modelUsage").is_some();
        let has_direct_usage = update
            .get("usage")
            .or_else(|| update.get("tokenUsage"))
            .or_else(|| update.get("token_usage"))
            .filter(|x| x.is_object())
            .is_some();

        if session_update != "turn_completed" && !has_model_usage && !has_direct_usage {
            continue;
        }

        let explicit_ts = v
            .get("timestamp")
            .or_else(|| update.get("timestamp"))
            .or_else(|| v.pointer("/_meta/agentTimestampMs"))
            .and_then(parse_timestamp_value);
        let timestamp = explicit_ts.unwrap_or(meta.timestamp);

        if let Some(model_map) = update
            .get("modelUsage")
            .or_else(|| update.pointer("/usage/modelUsage"))
            .and_then(|m| m.as_object())
        {
            for (model_name, u) in model_map {
                if let Some(ev) = build_grok_event(
                    "grok-build",
                    model_name,
                    u,
                    timestamp,
                    explicit_ts,
                    Some(&meta.session_id),
                    meta.project.as_deref(),
                    line_idx,
                ) {
                    out.push(ev);
                }
            }
            continue;
        }

        if let Some(u) = update
            .get("usage")
            .or_else(|| update.get("tokenUsage"))
            .or_else(|| update.get("token_usage"))
            .filter(|x| x.is_object())
        {
            let model_name = update
                .get("model")
                .or_else(|| v.get("model"))
                .and_then(|s| s.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&meta.model);
            if let Some(ev) = build_grok_event(
                "grok-build",
                model_name,
                u,
                timestamp,
                explicit_ts,
                Some(&meta.session_id),
                meta.project.as_deref(),
                line_idx,
            ) {
                out.push(ev);
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_grok_event(
    source: &str,
    model_name: &str,
    u: &Value,
    timestamp: Timestamp,
    explicit_ts: Option<Timestamp>,
    session_id: Option<&str>,
    project: Option<&str>,
    line_idx: usize,
) -> Option<UsageEvent> {
    let raw_input = u
        .get("inputTokens")
        .or_else(|| u.get("input_tokens"))
        .or_else(|| u.get("prompt_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let raw_output = u
        .get("outputTokens")
        .or_else(|| u.get("output_tokens"))
        .or_else(|| u.get("completion_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_read = u
        .get("cachedReadTokens")
        .or_else(|| u.get("cachedInputTokens"))
        .or_else(|| u.get("cache_read_input_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_write = u
        .get("cacheCreationTokens")
        .or_else(|| u.get("cache_creation_input_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let reasoning = u
        .get("reasoningTokens")
        .or_else(|| u.get("reasoning_tokens"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);

    if raw_input
        .saturating_add(raw_output)
        .saturating_add(cache_read)
        .saturating_add(cache_write)
        .saturating_add(reasoning)
        == 0
    {
        return None;
    }

    let (uncached_input, non_reasoning_output) =
        split_inclusive_tokens(raw_input, raw_output, cache_read, cache_write, reasoning);

    let cost = u
        .get("costUsdTicks")
        .and_then(|x| x.as_f64())
        .filter(|t| *t > 0.0)
        .map(|ticks| ticks * 1e-10)
        .or_else(|| {
            u.get("costUsd")
                .and_then(|x| x.as_f64())
                .filter(|c| *c > 0.0)
        })
        .or_else(|| {
            u.get("cost_usd")
                .and_then(|x| x.as_f64())
                .filter(|c| *c > 0.0)
        })
        .map(CostEstimate::reported)
        .or_else(|| {
            estimate_cost_with_provider(
                "grok",
                model_name,
                uncached_input,
                non_reasoning_output,
                cache_read,
                cache_write,
                reasoning,
            )
        });

    let ts_key = explicit_ts.map(format_timestamp).unwrap_or_default();
    let id = deterministic_id(&[
        source,
        session_id.unwrap_or(""),
        model_name,
        &line_idx.to_string(),
        &ts_key,
    ]);

    Some(UsageEvent {
        id,
        timestamp,
        provider: "grok".to_string(),
        source: source.to_string(),
        source_kind: SourceKind::LocalLog,
        model: model_name.to_string(),
        input_tokens: uncached_input,
        output_tokens: non_reasoning_output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        reasoning_tokens: reasoning,
        cost_usd: cost.map(|cost| cost.usd),
        cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
        accuracy: TokenAccuracy::Exact,
        session_id: session_id.map(|s| s.to_string()),
        project: project.map(|s| s.to_string()),
        title: None,
    })
}

fn parse_grok_usage_or_summary(
    path: &Path,
    meta: &GrokSessionMeta,
    out: &mut Vec<UsageEvent>,
) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let value = serde_json::from_str(&raw)?;
    push_grok_usage(&value, meta, out);
    Ok(())
}

fn push_grok_usage(v: &Value, meta: &GrokSessionMeta, out: &mut Vec<UsageEvent>) {
    if let Some(model_map) = v
        .get("modelUsage")
        .or_else(|| v.get("by_model"))
        .and_then(|m| m.as_object())
    {
        for (model_name, u) in model_map {
            if let Some(ev) = build_grok_event(
                "grok-build",
                model_name,
                u,
                meta.timestamp,
                None,
                Some(&meta.session_id),
                meta.project.as_deref(),
                0,
            ) {
                out.push(ev);
            }
        }
    } else if let Some(u) = v
        .get("usage")
        .or_else(|| v.get("totals"))
        .filter(|x| x.is_object())
    {
        if let Some(ev) = build_grok_event(
            "grok-build",
            &meta.model,
            u,
            meta.timestamp,
            None,
            Some(&meta.session_id),
            meta.project.as_deref(),
            0,
        ) {
            out.push(ev);
        }
    } else if v.get("input_tokens").is_some() || v.get("inputTokens").is_some() {
        if let Some(ev) = build_grok_event(
            "grok-build",
            &meta.model,
            v,
            meta.timestamp,
            None,
            Some(&meta.session_id),
            meta.project.as_deref(),
            0,
        ) {
            out.push(ev);
        }
    }
}

fn parse_grok_bot_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let session_id = path.file_stem().and_then(|s| s.to_str());
    let fallback_ts = common::file_mtime_utc(path);

    for (idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line_res)? else {
            continue;
        };
        let explicit_ts = v
            .get("timestamp")
            .or_else(|| v.get("createdAt"))
            .and_then(parse_timestamp_value);
        let ts = explicit_ts.unwrap_or(fallback_ts);
        let model = v
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("grok-bot");

        if let Some(u) = v.get("usage").filter(|x| x.is_object()) {
            if let Some(ev) =
                build_grok_event("grok-bot", model, u, ts, explicit_ts, session_id, None, idx)
            {
                out.push(ev);
            }
        }
    }
    Ok(())
}

fn parse_grok_bot_json(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let session_id = path.file_stem().and_then(|s| s.to_str());
    let fallback_ts = common::file_mtime_utc(path);

    if let Some(msgs) = v.get("messages").and_then(|m| m.as_array()) {
        for (idx, msg) in msgs.iter().enumerate() {
            let role = msg
                .get("role")
                .or_else(|| msg.get("sender"))
                .and_then(|s| s.as_str())
                .unwrap_or("assistant");
            let text = msg
                .get("content")
                .or_else(|| msg.get("message"))
                .or_else(|| msg.get("text"))
                .map(extract_json_text)
                .unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let model = msg
                .get("model")
                .and_then(|s| s.as_str())
                .unwrap_or("grok-bot")
                .to_string();
            let ts = msg
                .get("timestamp")
                .or_else(|| msg.get("createdAt"))
                .and_then(parse_timestamp_value)
                .unwrap_or(fallback_ts);
            let tokens = count_tokens(&text, Some(&model));
            let (input, output) =
                if role.eq_ignore_ascii_case("user") || role.eq_ignore_ascii_case("human") {
                    (tokens, 0)
                } else {
                    (0, tokens)
                };
            let id = deterministic_id(&["grok-bot", session_id.unwrap_or(""), &idx.to_string()]);
            let cost = estimate_cost_with_provider("grok", &model, input, output, 0, 0, 0);
            out.push(UsageEvent {
                id,
                timestamp: ts,
                provider: "grok".to_string(),
                source: "grok-bot".to_string(),
                source_kind: SourceKind::LocalLog,
                model: model.clone(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Estimated,
                session_id: session_id.map(|s| s.to_string()),
                project: None,
                title: None,
            });
        }
    }
    Ok(())
}

fn parse_grok_bot_sqlite(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let conn = open_sqlite_ro(path)?;
    let fallback_ts = common::file_mtime_utc(path);
    for table in ["messages", "chat_messages"] {
        if !common::sqlite_table_exists(&conn, table) {
            continue;
        }
        let mut stmt = conn.prepare(&format!("SELECT content FROM {table}"))?;
        let rows = stmt.query_map([], |row| Ok(sqlite_val_to_string(row.get_ref(0)?)))?;
        let sess = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("grokbot");
        for (idx, row) in rows.enumerate() {
            let text_opt = row?;
            let text = match text_opt {
                Some(t) if !t.trim().is_empty() => t,
                _ => continue,
            };
            let tokens = count_tokens(&text, Some("grok-bot"));
            let id = deterministic_id(&["grok-bot-db", sess, &idx.to_string()]);
            let cost = estimate_cost_with_provider("grok", "grok-bot", 0, tokens, 0, 0, 0);
            out.push(UsageEvent {
                id,
                timestamp: fallback_ts,
                provider: "grok".to_string(),
                source: "grok-bot".to_string(),
                source_kind: SourceKind::LocalLog,
                model: "grok-bot".to_string(),
                input_tokens: 0,
                output_tokens: tokens,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Estimated,
                session_id: Some(sess.to_string()),
                project: None,
                title: None,
            });
        }
    }
    Ok(())
}
