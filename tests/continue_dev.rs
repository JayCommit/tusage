mod common;

use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::collectors::continue_dev;

#[test]
fn dev_data_log_supplies_reported_usage() {
    let dir = tempdir().unwrap();
    let cont_file = dir.path().join("tokens_generated.jsonl");
    std::fs::write(
        &cont_file,
        r#"{"timestamp":"2026-03-02T08:00:00Z","model":"claude-3-5-sonnet","promptTokens":1400,"generatedTokens":310}"#,
    )
    .unwrap();
    let cont_evs = continue_dev::collect_path(&cont_file).unwrap();
    assert_eq!(cont_evs.len(), 1);
}

fn token_record(session: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "sessionId": session, "model": model, "timestamp": "2026-03-02T08:00:00Z",
        "promptTokens": 140, "generatedTokens": 31
    })
}

#[test]
fn copied_dev_data_keeps_the_same_event_ids_across_sessions() {
    let dir = tempdir().unwrap();
    let first = token_record("demo-a", "claude-sonnet-4");
    let second = token_record("demo-b", "gpt-4o");
    write_fixture(
        dir.path(),
        "dev_data/tokens_generated.jsonl",
        format!("{first}\n{second}"),
    );
    write_fixture(
        dir.path(),
        "backup/tokens_generated.jsonl",
        first.to_string(),
    );

    let events = continue_dev::collect_path(dir.path()).unwrap();
    assert_sessions(
        &events,
        &[("demo-a", "claude-sonnet-4"), ("demo-b", "gpt-4o")],
    );
    assert_duplicate_is_skipped(&events, "continue-dev");
}

#[test]
fn truncated_dev_data_line_does_not_hide_later_usage() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let record = token_record("demo-a", "claude-sonnet-4");
    let log = write_fixture(
        dir.path(),
        "tokens_generated.jsonl",
        format!("{{\"promptTokens\":\n{record}"),
    );

    let events = continue_dev::collect_path(&log).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].output_tokens, 31);
    assert_eq!(take_skip_counts().lines, 1);
}
