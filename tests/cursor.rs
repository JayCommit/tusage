mod common;

use common::sample_path;
use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use rusqlite::Connection;
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::{collectors::cursor, model::TokenAccuracy};

#[test]
fn usage_csv_preserves_token_breakdown() {
    let cur_csv = cursor::collect_path(&sample_path("cursor_usage.csv")).unwrap();
    assert_eq!(cur_csv.len(), 2);
    assert_eq!(cur_csv[0].accuracy, TokenAccuracy::Exact);
    assert_eq!(cur_csv[0].input_tokens, 3400);
    assert_eq!(cur_csv[0].cache_write_tokens, 1200);
    assert_eq!(cur_csv[0].cache_read_tokens, 24000);
    assert_eq!(cur_csv[0].output_tokens, 1150);
}

#[test]
fn state_db_reads_token_counts_from_blob_values() {
    let dir = tempdir().unwrap();
    let vscdb_path = dir.path().join("state.vscdb");
    let conn = Connection::open(&vscdb_path).unwrap();
    conn.execute(
        "CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value BLOB)",
        [],
    )
    .unwrap();
    let blob_payload = br#"{"type":2,"modelInfo":{"modelName":"claude-3.7-sonnet"},"createdAt":1740000000000,"tokenCount":{"inputTokens":1200,"outputTokens":450}}"#;
    conn.execute(
        "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
        rusqlite::params!["bubbleId:comp-1:b-1", &blob_payload[..]],
    )
    .unwrap();
    drop(conn);

    let events = cursor::collect_path(&vscdb_path).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 1200);
    assert_eq!(events[0].output_tokens, 450);
    assert_eq!(events[0].accuracy, TokenAccuracy::Exact);
}

#[test]
fn agent_transcript_records_cursor_agent_source() {
    let dir = tempdir().unwrap();
    let tr_dir = dir
        .path()
        .join("projects")
        .join("proj1")
        .join("agent-transcripts");
    std::fs::create_dir_all(&tr_dir).unwrap();
    std::fs::write(
        tr_dir.join("sess-a.jsonl"),
        r#"{"role":"user","timestamp":"2026-05-01T10:00:00Z","content":"Refactor this module to be DRY"}"#,
    )
    .unwrap();
    let tr_evs = cursor::collect_path(&dir.path().join("projects")).unwrap();
    assert_eq!(tr_evs.len(), 1);
    assert_eq!(tr_evs[0].source, "cursor-agent");
}

#[test]
fn usage_csv_rejects_unrelated_total_columns() {
    let dir = tempdir().unwrap();
    let fake_csv = dir.path().join("electricity_usage.csv");
    std::fs::write(
        &fake_csv,
        "date,kwh,total,cost\n2026-01-01,12,45.00,6.50\n2026-01-02,15,52.00,7.20\n",
    )
    .unwrap();

    let evs = cursor::collect_path(&fake_csv).unwrap();
    assert!(
        evs.is_empty(),
        "unrelated CSV with bare 'total' column must not be parsed as Cursor billing data"
    );
}

#[test]
fn invalid_sqlite_file_yields_no_events() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let bad_db = dir.path().join("state.vscdb");
    std::fs::write(&bad_db, b"not a sqlite file").unwrap();
    assert!(cursor::collect_path(&bad_db).unwrap().is_empty());
    assert_eq!(take_skip_counts().files, 1);
}

#[test]
fn inclusive_csv_input_without_uncached_column_is_cache_write() {
    let dir = tempdir().unwrap();
    let cursor_no_wo = dir.path().join("cursor_no_wo_cache.csv");
    std::fs::write(
        &cursor_no_wo,
        "Date,Model,Input (w/ Cache Write),Cache Read,Output Tokens,Cost\n2026-05-01T12:00:00Z,claude-sonnet-4,1500,5000,400,0.02\n",
    )
    .unwrap();
    let cur_evs = cursor::collect_path(&cursor_no_wo).unwrap();
    assert_eq!(cur_evs.len(), 1);
    assert_eq!(cur_evs[0].input_tokens, 0);
    assert_eq!(cur_evs[0].cache_write_tokens, 1500);
    assert_eq!(cur_evs[0].cache_read_tokens, 5000);
    assert_eq!(cur_evs[0].output_tokens, 400);
}

#[test]
fn nonfinite_csv_cost_is_replaced_by_an_estimate() {
    let dir = tempdir().unwrap();
    let cursor_no_wo = dir.path().join("cursor_no_wo_cache.csv");
    std::fs::write(
        &cursor_no_wo,
        "Date,Model,Input (w/ Cache Write),Cache Read,Output Tokens,Cost\n2026-05-01T12:00:00Z,claude-sonnet-4,1500,5000,400,inf\n",
    )
    .unwrap();
    let cur_evs = cursor::collect_path(&cursor_no_wo).unwrap();
    assert_eq!(cur_evs.len(), 1);
    assert!(cur_evs[0].cost_usd.unwrap_or(0.0).is_finite());
    assert_eq!(cur_evs[0].cost_usd, Some(0.013125));
}

const TRANSCRIPT: &str = r#"{"role":"assistant","model":"claude-sonnet-4","timestamp":"2026-06-01T10:00:00Z","content":"Alex, the parser is ready."}"#;

#[test]
fn copied_transcripts_keep_the_same_event_identity() {
    let dir = tempdir().unwrap();
    write_fixture(
        dir.path(),
        "demo/agent-transcripts/chat-a.jsonl",
        TRANSCRIPT,
    );
    write_fixture(
        dir.path(),
        "backup/agent-transcripts/chat-a.jsonl",
        TRANSCRIPT,
    );
    write_fixture(
        dir.path(),
        "demo/agent-transcripts/chat-b.jsonl",
        r#"{"role":"assistant","model":"gpt-4o","timestamp":"2026-06-01T11:00:00Z","content":"The fixtures are ready."}"#,
    );

    let events = cursor::collect_path(dir.path()).unwrap();
    assert_sessions(
        &events,
        &[("chat-a", "claude-sonnet-4"), ("chat-b", "gpt-4o")],
    );
    assert_duplicate_is_skipped(&events, "cursor-agent");
}

#[test]
fn malformed_transcript_line_does_not_hide_later_messages() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let path = write_fixture(
        dir.path(),
        "agent-transcripts/chat-a.jsonl",
        format!("{{\"role\":\n{TRANSCRIPT}"),
    );

    let events = cursor::collect_path(&path).unwrap();
    assert_eq!(events.len(), 1);
    assert!(events[0].output_tokens > 0);
    assert_eq!(take_skip_counts().lines, 1);
}
