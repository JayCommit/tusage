mod common;

use common::{assert_duplicate_is_skipped, write_fixture};
use tempfile::tempdir;
use tusage::collectors::aider;
use tusage::collectors::common::take_skip_counts;

#[test]
fn analytics_log_supplies_reported_usage() {
    let dir = tempdir().unwrap();
    let aider_jsonl = dir.path().join(".aider.analytics.jsonl");
    std::fs::write(
        &aider_jsonl,
        r#"{"time":"2026-03-03T10:00:00Z","properties":{"main_model":"gpt-4o","prompt_tokens":2000,"completion_tokens":500,"cost":0.01}}"#,
    )
    .unwrap();
    assert_eq!(aider::collect_path(&aider_jsonl).unwrap().len(), 1);
}

#[test]
fn markdown_history_estimates_usage() {
    let dir = tempdir().unwrap();
    let aider_md = dir.path().join(".aider.chat.history.md");
    std::fs::write(
        &aider_md,
        "# aider chat started at 2026-03-04 09:30:00\n#### Refactor the parser\nSure, here is the refactored parser implementation.\n",
    )
    .unwrap();
    assert_eq!(aider::collect_path(&aider_md).unwrap().len(), 1);
}

const ANALYTICS_EVENT: &str = r#"{"event":"message_send","time":"2026-03-03T10:00:00Z","properties":{"session_id":"demo-a","main_model":"gpt-4o","prompt_tokens":200,"completion_tokens":50}}"#;

#[test]
fn copied_analytics_keep_event_identity_across_project_sessions() {
    let dir = tempdir().unwrap();
    let first = write_fixture(dir.path(), "demo/.aider.analytics.jsonl", ANALYTICS_EVENT);
    let backup = write_fixture(dir.path(), "backup/.aider.analytics.jsonl", ANALYTICS_EVENT);
    let second = write_fixture(
        dir.path(),
        "sandbox/.aider.analytics.jsonl",
        r#"{"event":"message_send","time":"2026-03-03T11:00:00Z","properties":{"session_id":"demo-b","main_model":"claude-sonnet-4","prompt_tokens":100,"completion_tokens":25}}"#,
    );

    let mut events = aider::collect_path(&first).unwrap();
    events.extend(aider::collect_path(&second).unwrap());
    events.extend(aider::collect_path(&backup).unwrap());
    assert_eq!(events[0].model, "gpt-4o");
    assert_eq!(
        events[0].project.as_deref().map(std::path::Path::new),
        first.parent()
    );
    assert_eq!(events[1].model, "claude-sonnet-4");
    assert_eq!(
        events[1].project.as_deref().map(std::path::Path::new),
        second.parent()
    );
    assert_duplicate_is_skipped(&events, "aider");
}

#[test]
fn malformed_analytics_line_does_not_hide_later_usage() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let log = write_fixture(
        dir.path(),
        ".aider.analytics.jsonl",
        format!("{{\"event\":\n{ANALYTICS_EVENT}"),
    );

    let events = aider::collect_path(&log).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 200);
    assert_eq!(take_skip_counts().lines, 1);
}
