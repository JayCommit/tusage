mod common;

use common::{assert_duplicate_is_skipped, assert_sessions};
use rusqlite::Connection;
use std::path::Path;
use tempfile::tempdir;
use tusage::{
    collectors::{common::take_skip_counts, llm_cli},
    model::TokenAccuracy,
};

#[test]
fn responses_table_supplies_logged_usage() {
    let dir = tempdir().unwrap();
    let llm_db = dir.path().join("logs.db");
    let conn = open_log(&llm_db);
    conn.execute(
        "INSERT INTO responses VALUES ('r1','gpt-4o','hi','hello','c1','2026-03-01T12:00:00Z',150,420)",
        [],
    )
    .unwrap();
    drop(conn);
    let llm_evs = llm_cli::collect_path(&llm_db).unwrap();
    assert_eq!(llm_evs.len(), 1);
}

#[test]
fn restored_log_keeps_response_ids_stable_across_conversations() {
    let dir = tempdir().unwrap();
    let log = dir.path().join("logs.db");
    let conn = open_log(&log);
    let first_reply = "INSERT INTO responses VALUES
        ('reply-a','gpt-4o','Review my parser','Looks good','demo-a','2026-03-01T12:00:00Z',150,42)";
    conn.execute(first_reply, []).unwrap();
    let backup = dir.path().join("logs-backup.db");
    drop(conn);
    std::fs::copy(&log, &backup).unwrap();

    let conn = Connection::open(&log).unwrap();
    conn.execute_batch(
        "INSERT INTO responses VALUES
         ('reply-b','claude-sonnet-4','Explain this lexer','It reads tokens','demo-b','2026-03-01T13:00:00Z',210,63)",
    ).unwrap();
    drop(conn);

    let mut events = llm_cli::collect_path(&log).unwrap();
    events.extend(llm_cli::collect_path(&backup).unwrap());
    assert_sessions(
        &events,
        &[("demo-a", "gpt-4o"), ("demo-b", "claude-sonnet-4")],
    );
    assert_duplicate_is_skipped(&events, "llm-cli");
}

#[test]
fn missing_token_counts_fall_back_to_text_when_present() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let log = dir.path().join("logs.db");
    let conn = open_log(&log);
    conn.execute_batch(
        "INSERT INTO responses VALUES
         ('reply-empty','gpt-4o',NULL,NULL,'demo-a','2026-03-01T12:00:00Z',NULL,NULL),
         ('reply-legacy','gpt-4o','Review my parser','Looks good','demo-a','2026-03-01T12:01:00Z',NULL,NULL),
         ('reply-exact','gpt-4o','Review my lexer','Looks good','demo-b','2026-03-01T13:00:00Z',150,42)",
    ).unwrap();
    drop(conn);

    let events = llm_cli::collect_path(&log).unwrap();
    assert_eq!(events.len(), 2);
    assert!(events
        .iter()
        .any(|event| event.accuracy == TokenAccuracy::Estimated && event.output_tokens > 0));
    assert!(events
        .iter()
        .any(|event| event.accuracy == TokenAccuracy::Exact && event.output_tokens == 42));
}

fn open_log(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.execute(
        "CREATE TABLE responses (id TEXT PRIMARY KEY, model TEXT, prompt TEXT, response TEXT, conversation_id TEXT, datetime_utc TEXT, input_tokens INTEGER, output_tokens INTEGER)",
        [],
    )
    .unwrap();
    conn
}
