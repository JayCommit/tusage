use crate::collectors::common::{
    canonical_provider, extract_json_text, note_skipped_file, open_sqlite_ro, read_jsonl_line,
    sqlite_table_exists, walk_files_by_ext,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use rusqlite::types::ValueRef;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();

    for db_file in walk_files_by_ext(path, &["db", "sqlite"], 4) {
        if let Err(err) = parse_conversation_db(&db_file, &mut events) {
            note_skipped_file(&db_file, &err);
        }
    }

    for file in walk_files_by_ext(path, &["jsonl", "json"], 8) {
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name == "settings.json"
            || name == "config.json"
            || name == "auth.json"
            || name.ends_with(".url.json")
            || name == "transcript_full.jsonl"
        {
            continue;
        }

        if has_exact_sibling_conversation_db(&file) {
            continue;
        }

        let ext = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "jsonl" {
            if let Err(err) = parse_antigravity_jsonl(&file, &mut events) {
                note_skipped_file(&file, &err);
            }
        } else if ext == "json" {
            if let Err(err) = parse_antigravity_json(&file, &mut events) {
                note_skipped_file(&file, &err);
            }
        }
    }

    Ok(events)
}

fn has_exact_sibling_conversation_db(brain_file: &Path) -> bool {
    let comps: Vec<String> = brain_file
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    let Some(pos) = comps.iter().position(|c| c == "brain") else {
        return false;
    };
    let Some(conv_id) = comps.get(pos + 1) else {
        return false;
    };
    let mut root = std::path::PathBuf::new();
    for c in brain_file.components().take(pos) {
        root.push(c.as_os_str());
    }
    let db_path = root.join("conversations").join(format!("{conv_id}.db"));
    if !db_path.is_file() {
        return false;
    }
    if let Ok(conn) = open_sqlite_ro(&db_path) {
        if sqlite_table_exists(&conn, "gen_metadata") {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM gen_metadata", [], |r| r.get(0))
                .unwrap_or(0);
            return count > 0;
        }
    }
    false
}

pub fn parse_conversation_db(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let conn = open_sqlite_ro(path)?;
    if !sqlite_table_exists(&conn, "gen_metadata") {
        return Ok(());
    }

    let conv_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("antigravity")
        .to_string();
    let fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    let mut stmt = conn.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx ASC")?;
    let rows = stmt.query_map([], |row| {
        let idx: i64 = row.get(0)?;
        let blob: Option<Vec<u8>> = match row.get_ref(1)? {
            ValueRef::Blob(b) => Some(b.to_vec()),
            ValueRef::Text(t) => Some(t.to_vec()),
            _ => None,
        };
        Ok((idx, blob))
    })?;

    let mut last_model = "gemini-2.5-pro".to_string();

    for row_res in rows {
        let row_res = row_res?;
        let (idx, blob_opt) = row_res;
        let Some(blob) = blob_opt else {
            continue;
        };
        if blob.is_empty() {
            continue;
        }

        let Some(rec) = decode_gen_metadata_proto(&blob) else {
            continue;
        };

        let model = rec
            .served_model
            .or(rec.display_model)
            .or(rec.asked_model)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| last_model.clone());
        last_model = model.clone();

        // usage fields in protobuf field 1.4:
        //   1 = system/cache_write, 2 = input, 3 = total_output, 5 = cached_input,
        //   9 = thinking/reasoning, 10 = visible_content_output (where 3 == 9 + 10)
        let input = rec.input_tokens;
        let cached = rec.cached_tokens;
        let cache_write = rec.cache_write_tokens;
        let thinking = rec.thinking_tokens;
        let output = if rec.content_output_tokens > 0 {
            rec.content_output_tokens
        } else {
            rec.total_output_tokens.saturating_sub(thinking)
        };

        if input
            .saturating_add(cached)
            .saturating_add(cache_write)
            .saturating_add(output)
            .saturating_add(thinking)
            == 0
        {
            continue;
        }

        let uncached_in = if cached > 0 && input >= cached {
            input.saturating_sub(cached)
        } else {
            input
        };

        let provider = canonical_provider("", &model, "gemini");
        let cost = estimate_cost_with_provider(
            &provider,
            &model,
            uncached_in,
            output,
            cached,
            cache_write,
            thinking,
        );

        let id = deterministic_id(&["antigravity-db-v4", &conv_id, &idx.to_string()]);
        out.push(UsageEvent {
            id,
            timestamp: fallback_ts,
            provider,
            source: "antigravity".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: uncached_in,
            output_tokens: output,
            cache_read_tokens: cached,
            cache_write_tokens: cache_write,
            reasoning_tokens: thinking,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Exact,
            session_id: Some(conv_id.clone()),
            project: None,
            title: None,
        });
    }

    Ok(())
}

#[derive(Default, Debug)]
struct DecodedGenMetadata {
    served_model: Option<String>,
    display_model: Option<String>,
    asked_model: Option<String>,
    input_tokens: u64,
    cached_tokens: u64,
    cache_write_tokens: u64,
    total_output_tokens: u64,
    thinking_tokens: u64,
    content_output_tokens: u64,
}

fn read_varint(buf: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    while pos < buf.len() && shift < 64 {
        let byte = buf[pos];
        pos += 1;
        result |= ((byte & 0x7F) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Some((result, pos));
        }
        shift += 7;
    }
    None
}

fn walk_proto_fields<F>(buf: &[u8], mut cb: F)
where
    F: FnMut(u64, u64, u64, &[u8]),
{
    let mut i = 0usize;
    while i < buf.len() {
        let Some((tag, next)) = read_varint(buf, i) else {
            break;
        };
        i = next;
        let field_num = tag >> 3;
        let wire_type = tag & 0x7;
        match wire_type {
            0 => {
                let Some((val, next)) = read_varint(buf, i) else {
                    break;
                };
                i = next;
                cb(field_num, wire_type, val, &[]);
            }
            1 => {
                if i + 8 > buf.len() {
                    break;
                }
                i += 8;
            }
            2 => {
                let Some((len, next)) = read_varint(buf, i) else {
                    break;
                };
                i = next;
                let len = len as usize;
                if i.checked_add(len)
                    .map(|end| end <= buf.len())
                    .unwrap_or(false)
                {
                    let sub = &buf[i..i + len];
                    i += len;
                    cb(field_num, wire_type, 0, sub);
                } else {
                    break;
                }
            }
            5 => {
                if i + 4 > buf.len() {
                    break;
                }
                i += 4;
            }
            _ => break,
        }
    }
}

fn valid_model_string(bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?.trim();
    if s.len() >= 3
        && s.len() <= 120
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ' ' | '(' | ')')
        })
    {
        Some(s.to_string())
    } else {
        None
    }
}

fn decode_gen_metadata_proto(buf: &[u8]) -> Option<DecodedGenMetadata> {
    let mut rec = DecodedGenMetadata::default();
    let mut saw_usage = false;

    walk_proto_fields(buf, |fn_top, wt_top, _, sub_top| {
        if wt_top != 2 {
            return;
        }
        if fn_top == 1 {
            walk_proto_fields(sub_top, |f, wt, _, sub| {
                if wt != 2 {
                    return;
                }
                match f {
                    19 => {
                        if let Some(m) = valid_model_string(sub) {
                            rec.served_model = Some(m);
                        }
                    }
                    21 => {
                        if let Some(m) = valid_model_string(sub) {
                            rec.display_model = Some(m);
                        }
                    }
                    4 => {
                        walk_proto_fields(sub, |uf, uwt, uval, _| {
                            if uwt != 0 {
                                return;
                            }
                            match uf {
                                1 => {
                                    if rec.cache_write_tokens == 0 && uval < 50_000_000 {
                                        rec.cache_write_tokens = uval;
                                    }
                                }
                                2 => {
                                    rec.input_tokens = uval;
                                    saw_usage = true;
                                }
                                3 => {
                                    rec.total_output_tokens = uval;
                                    saw_usage = true;
                                }
                                5 => {
                                    rec.cached_tokens = uval;
                                    saw_usage = true;
                                }
                                9 => {
                                    rec.thinking_tokens = uval;
                                    saw_usage = true;
                                }
                                10 => {
                                    rec.content_output_tokens = uval;
                                    saw_usage = true;
                                }
                                _ => {}
                            }
                        });
                    }
                    _ => {}
                }
            });
        } else if fn_top == 3 {
            walk_proto_fields(sub_top, |f, wt, _, sub| {
                if wt == 2 && f == 28 {
                    if let Some(m) = valid_model_string(sub) {
                        rec.asked_model = Some(m);
                    }
                }
            });
        }
    });

    if saw_usage {
        Some(rec)
    } else {
        None
    }
}

fn is_user_role(role: &str) -> bool {
    let r = role.to_lowercase();
    r.contains("user") || r.contains("human") || r.contains("prompt") || r.contains("request")
}

fn extract_role(v: &Value) -> &str {
    v.get("role")
        .or_else(|| v.get("author"))
        .or_else(|| v.get("sender"))
        .or_else(|| v.get("type"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
}

fn parse_antigravity_jsonl(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let session_id = infer_session_id(path);
    let file_tag = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    for (idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, idx + 1, line_res)? else {
            continue;
        };

        let explicit_ts = v
            .get("timestamp")
            .or_else(|| v.get("createdAt"))
            .or_else(|| v.get("time"))
            .and_then(parse_timestamp_value);
        let ts = explicit_ts.unwrap_or(fallback_ts);

        let model = v
            .get("model")
            .or_else(|| v.pointer("/metadata/model"))
            .or_else(|| v.pointer("/response/modelVersion"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("gemini-2.5-pro")
            .to_string();

        if let Some(usage) = v
            .get("usageMetadata")
            .or_else(|| v.get("usage"))
            .or_else(|| v.pointer("/response/usageMetadata"))
            .filter(|u| u.is_object())
        {
            let input = usage
                .get("promptTokenCount")
                .or_else(|| usage.get("input_tokens"))
                .or_else(|| usage.get("inputTokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let output = usage
                .get("candidatesTokenCount")
                .or_else(|| usage.get("output_tokens"))
                .or_else(|| usage.get("outputTokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let cached = usage
                .get("cachedContentTokenCount")
                .or_else(|| usage.get("cached_tokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let thoughts = usage
                .get("thoughtsTokenCount")
                .or_else(|| usage.get("reasoning_tokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0);

            if input
                .saturating_add(output)
                .saturating_add(cached)
                .saturating_add(thoughts)
                > 0
            {
                let uncached_in = input.saturating_sub(cached);
                let provider = canonical_provider("", &model, "gemini");
                let ts_key = explicit_ts.map(format_timestamp).unwrap_or_default();
                let id = deterministic_id(&[
                    "antigravity-v4",
                    &session_id,
                    file_tag,
                    &idx.to_string(),
                    &ts_key,
                ]);
                let cost = estimate_cost_with_provider(
                    &provider,
                    &model,
                    uncached_in,
                    output,
                    cached,
                    0,
                    thoughts,
                );
                out.push(UsageEvent {
                    id,
                    timestamp: ts,
                    provider: provider.clone(),
                    source: "antigravity".to_string(),
                    source_kind: SourceKind::LocalLog,
                    model: model.clone(),
                    input_tokens: uncached_in,
                    output_tokens: output,
                    cache_read_tokens: cached,
                    cache_write_tokens: 0,
                    reasoning_tokens: thoughts,
                    cost_usd: cost.map(|cost| cost.usd),
                    cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                    accuracy: TokenAccuracy::Exact,
                    session_id: Some(session_id.clone()),
                    project: None,
                    title: None,
                });
                continue;
            }
        }

        let role = extract_role(&v);
        if role.is_empty() {
            continue;
        }
        let text = v
            .get("content")
            .or_else(|| v.get("text"))
            .or_else(|| v.get("message"))
            .or_else(|| v.get("parts"))
            .map(extract_json_text)
            .unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let est = count_tokens(&text, Some(&model));
        if est == 0 {
            continue;
        }
        let (input, output) = if is_user_role(role) {
            (est, 0)
        } else {
            (0, est)
        };
        let provider = canonical_provider("", &model, "gemini");
        let id = deterministic_id(&[
            "antigravity-est-v4",
            &session_id,
            file_tag,
            &idx.to_string(),
        ]);
        let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);
        out.push(UsageEvent {
            id,
            timestamp: ts,
            provider: provider.clone(),
            source: "antigravity".to_string(),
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
            session_id: Some(session_id.clone()),
            project: None,
            title: None,
        });
    }

    Ok(())
}

fn parse_antigravity_json(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let raw = std::fs::read_to_string(path)?;
    let v: Value = serde_json::from_str(&raw)?;
    let session_id = infer_session_id(path);
    let file_tag = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let fallback_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now);

    let turns = v
        .get("messages")
        .or_else(|| v.get("turns"))
        .or_else(|| v.get("events"))
        .and_then(|a| a.as_array());

    let Some(items) = turns else {
        return Ok(());
    };

    for (idx, item) in items.iter().enumerate() {
        let model = item
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("gemini-2.5-pro")
            .to_string();
        let ts = item
            .get("timestamp")
            .and_then(parse_timestamp_value)
            .unwrap_or(fallback_ts);
        let role = extract_role(item);
        let text = item
            .get("content")
            .or_else(|| item.get("text"))
            .map(extract_json_text)
            .unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let est = count_tokens(&text, Some(&model));
        if est == 0 {
            continue;
        }
        let (input, output) = if is_user_role(role) {
            (est, 0)
        } else {
            (0, est)
        };
        let provider = canonical_provider("", &model, "gemini");
        let id = deterministic_id(&[
            "antigravity-json-v4",
            &session_id,
            file_tag,
            &idx.to_string(),
        ]);
        let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);
        out.push(UsageEvent {
            id,
            timestamp: ts,
            provider: provider.clone(),
            source: "antigravity".to_string(),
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
            session_id: Some(session_id.clone()),
            project: None,
            title: None,
        });
    }

    Ok(())
}

fn infer_session_id(path: &Path) -> String {
    let comps: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if let Some(pos) = comps
        .iter()
        .position(|c| c == "brain" || c == "conversations")
    {
        if let Some(id) = comps.get(pos + 1) {
            return id.clone();
        }
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("antigravity")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{decode_gen_metadata_proto, walk_proto_fields};

    #[test]
    fn walker_decodes_multibyte_varint() {
        let mut fields = Vec::new();
        walk_proto_fields(b"\x10\xac\x02", |field, wire, value, bytes| {
            assert!(bytes.is_empty());
            fields.push((field, wire, value));
        });
        assert_eq!(fields, [(2, 0, 300)]);
    }

    #[test]
    fn walker_slices_length_delimited_fields() {
        let mut fields = Vec::new();
        walk_proto_fields(b"\x0a\x04alex\x12\x00", |field, wire, value, bytes| {
            assert_eq!(wire, 2);
            assert_eq!(value, 0);
            fields.push((field, bytes.to_vec()));
        });
        assert_eq!(fields, [(1, b"alex".to_vec()), (2, Vec::new())]);
    }

    #[test]
    fn metadata_decoder_walks_nested_model_and_usage_fields() {
        // Field 1 contains model (19) and usage (4).
        let metadata = b"\x0a\x0f\x9a\x01\x06gemini\x22\x04\x10\x64\x18\x1e";
        let decoded = decode_gen_metadata_proto(metadata).unwrap();
        assert_eq!(decoded.served_model.as_deref(), Some("gemini"));
        assert_eq!(decoded.input_tokens, 100);
        assert_eq!(decoded.total_output_tokens, 30);
    }

    #[test]
    fn walker_stops_at_truncated_fields_after_valid_data() {
        for tail in [b"\x80".as_slice(), b"\x10\x80", b"\x12\x80", b"\x12\x03x"] {
            let mut payload = b"\x08\x07".to_vec();
            payload.extend_from_slice(tail);
            let mut fields = Vec::new();
            walk_proto_fields(&payload, |field, wire, value, _| {
                fields.push((field, wire, value))
            });
            assert_eq!(fields, [(1, 0, 7)]);
        }
        assert!(decode_gen_metadata_proto(b"\x0a\x03\x22\x01").is_none());
    }
}
