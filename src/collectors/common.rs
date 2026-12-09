use anyhow::{Context, Result};
use jiff::Timestamp;
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde_json::Value;
use std::cell::RefCell;
use std::fmt::Display;
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use walkdir::WalkDir;

#[derive(Debug, Clone, Default)]
pub struct SkipCounts {
    pub files: usize,
    pub lines: usize,
    pub examples: Vec<String>,
}

thread_local! {
    static SKIP_COUNTS: RefCell<SkipCounts> = RefCell::new(SkipCounts::default());
}

pub fn note_skipped_file(path: &Path, err: &impl Display) {
    SKIP_COUNTS.with_borrow_mut(|counts| {
        counts.files += 1;
        add_skip_example(counts, path, err);
    });
}

pub fn note_skipped_line() {
    SKIP_COUNTS.with_borrow_mut(|counts| counts.lines += 1);
}

pub fn take_skip_counts() -> SkipCounts {
    SKIP_COUNTS.with_borrow_mut(std::mem::take)
}

fn add_skip_example(counts: &mut SkipCounts, path: &Path, err: &impl Display) {
    if counts.examples.len() < 10 {
        counts.examples.push(format!("{}: {err}", path.display()));
    }
}

pub(super) fn note_malformed_line(path: &Path, err: &impl Display) {
    note_skipped_line();
    SKIP_COUNTS.with_borrow_mut(|counts| add_skip_example(counts, path, err));
}

pub(super) fn parse_json_line(path: &Path, line: &str) -> Option<Value> {
    match serde_json::from_str(line) {
        Ok(value) => Some(value),
        Err(err) => {
            note_malformed_line(path, &err);
            None
        }
    }
}

pub(super) fn read_jsonl_line(
    path: &Path,
    line_number: usize,
    line: io::Result<String>,
) -> Result<Option<Value>> {
    let err = match line {
        Ok(line) => match serde_json::from_str(&line) {
            Ok(value) => return Ok(Some(value)),
            Err(err) => anyhow::Error::from(err),
        },
        Err(err) if err.kind() == io::ErrorKind::InvalidData => err.into(),
        Err(err) => return Err(err.into()),
    };
    note_malformed_line(path, &format_args!("line {line_number}: {err}"));
    Ok(None)
}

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

pub struct SqliteSnapshot {
    conn: Connection,
    _dir: TempDir,
}

impl Deref for SqliteSnapshot {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.conn
    }
}

pub fn open_sqlite_ro(path: &Path) -> Result<SqliteSnapshot> {
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("snapshot.sqlite");
    std::fs::copy(path, &copy).with_context(|| format!("Copying {}", path.display()))?;
    for suffix in ["-wal", "-shm"] {
        let mut source = path.as_os_str().to_os_string();
        source.push(suffix);
        let target = dir.path().join(format!("snapshot.sqlite{suffix}"));
        match std::fs::copy(&source, target) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("Copying {}", Path::new(&source).display()))
            }
        }
    }

    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(copy, flags)?;
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(()))?;
    Ok(SqliteSnapshot { conn, _dir: dir })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inclusive_counts_exclude_cached_and_reasoning_tokens() {
        assert_eq!(split_inclusive_tokens(120, 50, 40, 30, 20), (50, 30));
    }

    #[test]
    fn inclusive_counts_saturate_when_components_exceed_totals() {
        assert_eq!(split_inclusive_tokens(10, 50, 8, 5, 20), (0, 30));
        assert_eq!(split_inclusive_tokens(120, 10, 40, 30, 20), (50, 0));
        assert_eq!(split_inclusive_tokens(10, 0, u64::MAX, 1, 0), (0, 0));
    }

    #[test]
    fn claude_match_takes_precedence_over_openai_match() {
        assert_eq!(
            canonical_provider(" Anthropic ", "gpt-4o", "cursor"),
            "claude"
        );
        assert_eq!(
            canonical_provider(" OpenAI ", "claude-sonnet-4", "cursor"),
            "claude"
        );
    }

    #[test]
    fn empty_provider_hint_uses_fallback_for_unknown_models() {
        assert_eq!(canonical_provider(" ", "custom-model", "cursor"), "cursor");
        assert_eq!(canonical_provider("", "gemini-2.5-pro", "cursor"), "gemini");
    }

    #[test]
    fn skip_counts_reset_and_cap_examples_per_thread() {
        let path = Path::new("usage.jsonl");
        note_skipped_file(path, &"permission denied");
        note_skipped_line();
        for _ in 0..12 {
            note_malformed_line(path, &"invalid JSON");
        }

        let other = std::thread::spawn(take_skip_counts).join().unwrap();
        assert_eq!((other.files, other.lines), (0, 0));
        let counts = take_skip_counts();
        assert_eq!((counts.files, counts.lines), (1, 13));
        assert_eq!(counts.examples.len(), 10);
        assert_eq!(counts.examples[0], "usage.jsonl: permission denied");
        assert_eq!(counts.examples[1], "usage.jsonl: invalid JSON");

        let reset = take_skip_counts();
        assert_eq!((reset.files, reset.lines), (0, 0));
        assert!(reset.examples.is_empty());
    }

    #[test]
    fn snapshot_reads_rows_still_in_the_wal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.db");
        let conn = Connection::open(&path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE usage (tokens INTEGER);
             PRAGMA wal_checkpoint(TRUNCATE);
             INSERT INTO usage VALUES (42);",
        )?;
        let without_wal = dir.path().join("without-wal.db");
        std::fs::copy(&path, &without_wal)?;
        let count: i64 =
            Connection::open(without_wal)?
                .query_row("SELECT COUNT(*) FROM usage", [], |row| row.get(0))?;
        assert_eq!(count, 0);

        let snapshot = open_sqlite_ro(&path)?;
        let tokens: i64 = snapshot.query_row("SELECT tokens FROM usage", [], |row| row.get(0))?;
        assert_eq!(tokens, 42);
        Ok(())
    }
}
