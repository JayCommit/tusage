use jiff::Timestamp;
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub fn canonical_provider(raw_hint: &str, model: &str, fallback: &str) -> String {
    let r = raw_hint.trim().to_lowercase();
    let m = model.trim().to_lowercase();

    if r.contains("anthropic")
        || r.contains("claude")
        || m.contains("claude")
        || m.contains("sonnet")
        || m.contains("opus")
        || m.contains("haiku")
    {
        "claude".to_string()
    } else if r.contains("openai")
        || r.contains("chatgpt")
        || r.contains("codex")
        || m.contains("gpt-")
        || m.contains("gpt4")
        || m.contains("gpt5")
        || m.contains("codex")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.starts_with("o5")
        || m.contains("/o1")
        || m.contains("/o3")
        || m.contains("/o4")
    {
        "openai".to_string()
    } else if r.contains("xai") || r.contains("x-ai") || r.contains("grok") || m.contains("grok") {
        "grok".to_string()
    } else if r.contains("google")
        || r.contains("gemini")
        || r.contains("antigravity")
        || m.contains("gemini")
    {
        "gemini".to_string()
    } else if r.contains("cursor") {
        "cursor".to_string()
    } else if r.contains("copilot") {
        "copilot".to_string()
    } else if !r.is_empty() {
        r
    } else {
        fallback.to_string()
    }
}

pub fn open_sqlite_ro(path: &Path) -> rusqlite::Result<Connection> {
    let std_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if let Ok(conn) = Connection::open_with_flags(path, std_flags) {
        let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
        if conn
            .query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |_| Ok(()))
            .is_ok()
        {
            return Ok(conn);
        }
    }

    let abs_path = std::fs::canonicalize(path)
        .or_else(|_| std::env::current_dir().map(|d| d.join(path)))
        .unwrap_or_else(|_| path.to_path_buf());
    let path_str = abs_path.to_string_lossy().replace('\\', "/");
    let uri = if path_str.starts_with('/') {
        format!("file://{}?mode=ro&immutable=1", encode_uri_path(&path_str))
    } else {
        format!("file:///{}?mode=ro&immutable=1", encode_uri_path(&path_str))
    };

    let uri_flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;

    Connection::open_with_flags(&uri, uri_flags)
}

fn encode_uri_path(p: &str) -> String {
    p.replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
        .replace(' ', "%20")
}

pub fn sqlite_table_exists(conn: &Connection, table_name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table_name],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

pub fn sqlite_val_to_string(val: ValueRef<'_>) -> Option<String> {
    match val {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok().map(|s| s.to_string()),
        ValueRef::Blob(bytes) => String::from_utf8(bytes.to_vec()).ok(),
        _ => None,
    }
}

/// Splits inclusive totals (`raw_input` includes cache, `raw_output` includes reasoning) into disjoint buckets.
pub fn split_inclusive_tokens(
    raw_input: u64,
    raw_output: u64,
    cache_read: u64,
    cache_write: u64,
    reasoning: u64,
) -> (u64, u64) {
    let uncached_input = raw_input.saturating_sub(cache_read.saturating_add(cache_write));
    let non_reasoning_output = raw_output.saturating_sub(reasoning);
    (uncached_input, non_reasoning_output)
}

pub fn walk_files_by_ext(path: &Path, exts: &[&str], max_depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if path.is_file() {
        if has_matching_ext(path, exts) {
            out.push(path.to_path_buf());
        }
        return out;
    }
    if path.is_dir() {
        for entry in WalkDir::new(path)
            .max_depth(max_depth)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                name != "node_modules" && name != ".git"
            })
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if entry.file_type().is_file() && has_matching_ext(p, exts) {
                out.push(p.to_path_buf());
            }
        }
    }
    out
}

fn has_matching_ext(p: &Path, exts: &[&str]) -> bool {
    if exts.is_empty() {
        return true;
    }
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    exts.iter().any(|e| *e == ext)
}

pub fn extract_json_text(v: &Value) -> String {
    let mut out = String::new();
    match v {
        Value::String(s) => out.push_str(s),
        Value::Array(arr) => {
            for item in arr {
                let sub = extract_json_text(item);
                if !sub.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&sub);
                }
            }
        }
        Value::Object(map) => {
            for key in ["text", "value", "content", "message", "parts"] {
                if let Some(child) = map.get(key) {
                    let sub = extract_json_text(child);
                    if !sub.is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&sub);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

pub fn file_mtime_utc(path: &Path) -> Timestamp {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok())
        .unwrap_or_else(Timestamp::now)
}

pub fn read_to_string_capped(path: &Path, max_bytes: u64) -> anyhow::Result<String> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > max_bytes {
        anyhow::bail!(
            "file {} exceeds max size ({} > {} bytes)",
            path.display(),
            meta.len(),
            max_bytes
        );
    }

    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        anyhow::bail!(
            "file {} exceeded max size while reading (> {} bytes)",
            path.display(),
            max_bytes
        );
    }

    Ok(String::from_utf8(buf)?)
}
