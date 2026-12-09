use crate::collectors::common::{
    extract_json_text, open_sqlite_ro, sqlite_table_exists, sqlite_val_to_string,
};
use crate::collectors::{parse_timestamp_str, parse_timestamp_value};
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
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "csv" {
            parse_cursor_csv(path, &mut events)?;
        } else if ext == "jsonl" {
            let _ = parse_agent_transcript_jsonl(path, &mut events);
        } else if name == "store.db" {
            let _ = parse_chat_store_db(path, &mut events);
        } else {
            let _ = parse_state_vscdb(path, &mut events);
        }
    } else if path.is_dir() {
        for entry in WalkDir::new(path)
            .max_depth(5)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                name != "node_modules" && name != ".git"
            })
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();

            if name == "state.vscdb" {
                let _ = parse_state_vscdb(p, &mut events);
            } else if name == "store.db" {
                let _ = parse_chat_store_db(p, &mut events);
            } else if ext == "jsonl" && p.to_string_lossy().contains("agent-transcripts") {
                let _ = parse_agent_transcript_jsonl(p, &mut events);
            } else if ext == "csv" && (name.contains("cursor") || name.contains("usage")) {
                let _ = parse_cursor_csv(p, &mut events);
            }
        }
    }
    Ok(events)
}

pub fn parse_cursor_csv(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_path(path)?;

    let headers: Vec<String> = rdr
        .headers()?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();

    let find_col = |candidates: &[&str]| -> Option<usize> {
        for c in candidates {
            if let Some(pos) = headers.iter().position(|h| h == c) {
                return Some(pos);
            }
        }
        for c in candidates {
            if let Some(pos) = headers.iter().position(|h| h.contains(c)) {
                return Some(pos);
            }
        }
        None
    };

    let idx_date = find_col(&["date", "timestamp", "time"]);
    let idx_model = find_col(&["model"]);
    let idx_kind = find_col(&["kind", "type"]);
    let idx_in_w_cache = find_col(&["input (w/ cache write)", "cache write"]);
    let idx_in_wo_cache = find_col(&["input (w/o cache write)", "input tokens", "input"]);
    let idx_in_wo_cache = idx_in_wo_cache.filter(|&i| Some(i) != idx_in_w_cache);
    let idx_cache_read = find_col(&["cache read"]);
    let idx_output = find_col(&["output tokens", "output"]);
    let idx_total = find_col(&["total tokens"]);
    let idx_cost = find_col(&["cost"]);

    let has_token_col = idx_in_w_cache.is_some()
        || idx_in_wo_cache.is_some()
        || idx_cache_read.is_some()
        || idx_output.is_some()
        || idx_total.is_some();
    if idx_model.is_none() || !has_token_col {
        return Ok(());
    }

    let parse_u64 = |rec: &csv::StringRecord, idx: Option<usize>| -> u64 {
        idx.and_then(|i| rec.get(i))
            .map(|s| s.trim().replace(',', ""))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };

    for (row_idx, result) in rdr.records().enumerate() {
        let rec = match result {
            Ok(r) => r,
            Err(_) => continue,
        };

        let date_str = idx_date.and_then(|i| rec.get(i)).unwrap_or("");
        let timestamp = parse_timestamp_str(date_str).unwrap_or_else(Timestamp::now);
        let model = idx_model
            .and_then(|i| rec.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "cursor-unknown".to_string());
        let kind = idx_kind
            .and_then(|i| rec.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let cache_write = parse_u64(&rec, idx_in_w_cache);
        let mut input = parse_u64(&rec, idx_in_wo_cache);
        let cache_read = parse_u64(&rec, idx_cache_read);
        let output = parse_u64(&rec, idx_output);
        let total_col = parse_u64(&rec, idx_total);

        if input
            .saturating_add(output)
            .saturating_add(cache_read)
            .saturating_add(cache_write)
            == 0
            && total_col > 0
        {
            input = total_col;
        }
        if input
            .saturating_add(output)
            .saturating_add(cache_read)
            .saturating_add(cache_write)
            == 0
        {
            continue;
        }

        let cost_usd = idx_cost
            .and_then(|i| rec.get(i))
            .map(|s| s.trim().trim_start_matches('$').replace(',', ""))
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|c| c.is_finite())
            .or_else(|| {
                estimate_cost_with_provider(
                    "cursor",
                    &model,
                    input,
                    output,
                    cache_read,
                    cache_write,
                    0,
                )
            });

        let id = deterministic_id(&[
            "cursor-csv",
            date_str,
            &model,
            &input.to_string(),
            &output.to_string(),
            &cache_read.to_string(),
            &cache_write.to_string(),
            &row_idx.to_string(),
        ]);

        out.push(UsageEvent {
            id,
            timestamp,
            provider: "cursor".to_string(),
            source: "cursor-csv".to_string(),
            source_kind: SourceKind::Export,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            reasoning_tokens: 0,
            cost_usd,
            accuracy: TokenAccuracy::Exact,
            session_id: None,
            project: None,
            title: kind,
        });
    }

    Ok(())
}

pub fn parse_state_vscdb(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let conn = open_sqlite_ro(path)?;
    let before = out.len();

    if sqlite_table_exists(&conn, "cursorDiskKV") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT key, value FROM cursorDiskKV WHERE key LIKE 'bubbleId:%'")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                let key: String = row.get(0)?;
                let val_str = row.get_ref(1).ok().and_then(sqlite_val_to_string);
                Ok((key, val_str))
            }) {
                for row_res in rows.flatten() {
                    let (key, val_opt) = row_res;
                    let val_str = match val_opt {
                        Some(s) if !s.trim().is_empty() => s,
                        _ => continue,
                    };
                    let v: Value = match serde_json::from_str(&val_str) {
                        Ok(v) => v,
                        Err(_) => continue,
                    };

                    let model = v
                        .pointer("/modelInfo/modelName")
                        .or_else(|| v.get("modelName"))
                        .or_else(|| v.get("model"))
                        .and_then(|s| s.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("cursor-composer")
                        .to_string();

                    let timestamp = v
                        .get("createdAt")
                        .or_else(|| v.get("timestamp"))
                        .or_else(|| v.pointer("/timingInfo/clientStartTime"))
                        .and_then(parse_timestamp_value)
                        .unwrap_or_else(Timestamp::now);

                    let mut input = v
                        .pointer("/tokenCount/inputTokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let mut output = v
                        .pointer("/tokenCount/outputTokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);

                    let mut accuracy = TokenAccuracy::Exact;
                    if input == 0 && output == 0 {
                        let text = v
                            .get("text")
                            .or_else(|| v.get("rawText"))
                            .map(extract_json_text)
                            .unwrap_or_default();
                        if text.trim().is_empty() {
                            continue;
                        }
                        let est = count_tokens(&text, Some(&model));
                        let bubble_type = v.get("type").and_then(|x| x.as_i64()).unwrap_or(2);
                        if bubble_type == 1 {
                            input = est;
                        } else {
                            output = est;
                        }
                        accuracy = TokenAccuracy::Estimated;
                    }

                    let parts: Vec<&str> = key.split(':').collect();
                    let session_id = parts.get(1).map(|s| s.to_string());
                    let id = deterministic_id(&["cursor-local", &key]);
                    let cost_usd =
                        estimate_cost_with_provider("cursor", &model, input, output, 0, 0, 0);

                    out.push(UsageEvent {
                        id,
                        timestamp,
                        provider: "cursor".to_string(),
                        source: "cursor-local".to_string(),
                        source_kind: SourceKind::LocalLog,
                        model,
                        input_tokens: input,
                        output_tokens: output,
                        cache_read_tokens: 0,
                        cache_write_tokens: 0,
                        reasoning_tokens: 0,
                        cost_usd,
                        accuracy,
                        session_id,
                        project: None,
                        title: None,
                    });
                }
            }
        }
    }

    if out.len() == before && sqlite_table_exists(&conn, "ItemTable") {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT key, value FROM ItemTable WHERE key IN ('aiService.generations', 'aiService.prompts')",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| {
                let key: String = row.get(0)?;
                let val = row.get_ref(1).ok().and_then(sqlite_val_to_string);
                Ok((key, val))
            }) {
                let db_tag = path.display().to_string();
                for (key, val_opt) in rows.flatten() {
                    let val_str = match val_opt {
                        Some(s) => s,
                        None => continue,
                    };
                    let arr = match serde_json::from_str::<Value>(&val_str) {
                        Ok(Value::Array(a)) => a,
                        _ => continue,
                    };
                    for (idx, item) in arr.iter().enumerate() {
                        let text = item
                            .get("textDescription")
                            .or_else(|| item.get("text"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("");
                        if text.trim().is_empty() {
                            continue;
                        }
                        let ts = item
                            .get("unixMs")
                            .and_then(parse_timestamp_value)
                            .unwrap_or_else(Timestamp::now);
                        let est = count_tokens(text, Some("cursor-composer"));
                        if est == 0 {
                            continue;
                        }
                        let is_prompt = key.ends_with("prompts");
                        let (input, output) = if is_prompt { (est, 0) } else { (0, est) };
                        let id = deterministic_id(&["cursor-item", &db_tag, &key, &idx.to_string()]);
                        out.push(UsageEvent {
                            id,
                            timestamp: ts,
                            provider: "cursor".to_string(),
                            source: "cursor-local".to_string(),
                            source_kind: SourceKind::LocalLog,
                            model: "cursor-composer".to_string(),
                            input_tokens: input,
                            output_tokens: output,
                            cache_read_tokens: 0,
                            cache_write_tokens: 0,
                            reasoning_tokens: 0,
                            cost_usd: estimate_cost_with_provider(
                                "cursor",
                                "cursor-composer",
                                input,
                                output,
                                0,
                                0,
                                0,
                            ),
                            accuracy: TokenAccuracy::Estimated,
                            session_id: None,
                            project: None,
                            title: None,
                        });
                    }
                }
            }
        }
    }

    Ok(())
}

fn parse_agent_transcript_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = match line_res {
            Ok(l) if !l.trim().is_empty() => l,
            _ => continue,
        };
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let role = v
            .get("role")
            .and_then(|s| s.as_str())
            .unwrap_or("assistant");
        let model = v
            .get("model")
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("cursor-agent")
            .to_string();
        let ts = v
            .get("timestamp")
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);

        let text = v
            .pointer("/message/content")
            .or_else(|| v.get("content"))
            .or_else(|| v.get("text"))
            .map(extract_json_text)
            .unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let tokens = count_tokens(&text, Some(&model));
        if tokens == 0 {
            continue;
        }
        let (input, output) = if role.eq_ignore_ascii_case("user") {
            (tokens, 0)
        } else {
            (0, tokens)
        };

        let id = deterministic_id(&[
            "cursor-transcript",
            session_id.as_deref().unwrap_or(""),
            &idx.to_string(),
        ]);

        out.push(UsageEvent {
            id,
            timestamp: ts,
            provider: "cursor".to_string(),
            source: "cursor-agent".to_string(),
            source_kind: SourceKind::LocalLog,
            model: model.clone(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: estimate_cost_with_provider("cursor", &model, input, output, 0, 0, 0),
            accuracy: TokenAccuracy::Estimated,
            session_id: session_id.clone(),
            project: None,
            title: None,
        });
    }

    Ok(())
}

fn parse_chat_store_db(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let conn = open_sqlite_ro(path)?;
    if !sqlite_table_exists(&conn, "blobs") {
        return Ok(());
    }

    let session_id = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    let mut stmt = conn.prepare("SELECT id, data FROM blobs ORDER BY rowid ASC")?;
    let rows = stmt.query_map([], |row| {
        let id = row
            .get_ref(0)
            .ok()
            .and_then(sqlite_val_to_string)
            .unwrap_or_default();
        let data = row.get_ref(1).ok().and_then(sqlite_val_to_string);
        Ok((id, data))
    })?;

    for (idx, row_res) in rows.flatten().enumerate() {
        let (blob_id, data_opt) = row_res;
        let data_str = match data_opt {
            Some(s) if s.trim_start().starts_with('{') => s,
            _ => continue,
        };
        let v: Value = match serde_json::from_str(&data_str) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let role = v.get("role").and_then(|s| s.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let text = v.get("content").map(extract_json_text).unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let tokens = count_tokens(&text, Some("cursor-agent"));
        if tokens == 0 {
            continue;
        }
        let (input, output) = if role == "user" {
            (tokens, 0)
        } else {
            (0, tokens)
        };
        let idx_part = if blob_id.is_empty() {
            idx.to_string()
        } else {
            String::new()
        };
        let id = deterministic_id(&[
            "cursor-store",
            session_id.as_deref().unwrap_or(""),
            if blob_id.is_empty() { "" } else { &blob_id },
            &idx_part,
        ]);

        out.push(UsageEvent {
            id,
            timestamp: fallback_ts,
            provider: "cursor".to_string(),
            source: "cursor-local".to_string(),
            source_kind: SourceKind::LocalLog,
            model: "cursor-agent".to_string(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: estimate_cost_with_provider("cursor", "cursor-agent", input, output, 0, 0, 0),
            accuracy: TokenAccuracy::Estimated,
            session_id: session_id.clone(),
            project: None,
            title: None,
        });
    }

    Ok(())
}
