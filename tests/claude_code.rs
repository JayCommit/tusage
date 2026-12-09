mod common;

use common::sample_path;
use common::{assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::{collectors::claude_code, model::TokenAccuracy};

#[test]
fn sample_messages_report_exact_usage() {
    let cc = claude_code::collect_path(&sample_path("claude_code_session.jsonl")).unwrap();
    assert_eq!(cc.len(), 2);
    assert!(cc.iter().all(|e| e.accuracy == TokenAccuracy::Exact));
}

#[test]
fn corrupt_log_with_no_usage_yields_no_events() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let bad_jsonl = dir.path().join("corrupt.jsonl");
    std::fs::write(&bad_jsonl, "{{broken\n{\"type\":\"assistant\"}\n").unwrap();
    assert!(claude_code::collect_path(&bad_jsonl).unwrap().is_empty());
    assert_eq!(take_skip_counts().lines, 1);
}

fn assistant_message(session: &str, model: &str, output_tokens: u64) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "timestamp": "2026-06-01T10:00:00Z",
        "sessionId": session,
        "requestId": format!("request-{session}"),
        "cwd": "/home/alex/projects/demo",
        "message": {
            "id": format!("message-{session}"),
            "model": model,
            "usage": {"input_tokens": 200, "output_tokens": output_tokens}
        }
    })
}

#[test]
fn streaming_snapshots_keep_the_largest_usage_per_message() {
    let dir = tempdir().unwrap();
    let partial = assistant_message("demo-a", "claude-sonnet-4", 12);
    let complete = assistant_message("demo-a", "claude-sonnet-4", 42);
    let second = assistant_message("demo-b", "claude-haiku-4.5", 17);
    write_fixture(
        dir.path(),
        "demo-a.jsonl",
        format!("{partial}\n{complete}\n{partial}"),
    );
    write_fixture(dir.path(), "demo-b.jsonl", second.to_string());

    let events = claude_code::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 2);
    assert_sessions(
        &events,
        &[
            ("demo-a", "claude-sonnet-4"),
            ("demo-b", "claude-haiku-4.5"),
        ],
    );
    assert_eq!(
        events
            .iter()
            .find(|event| event.model == "claude-sonnet-4")
            .unwrap()
            .output_tokens,
        42
    );
}

#[test]
fn truncated_log_line_does_not_hide_later_usage() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let message = assistant_message("demo-a", "claude-sonnet-4", 42);
    let log = write_fixture(dir.path(), "demo.jsonl", format!("{{\"type\":\n{message}"));

    let events = claude_code::collect_path(&log).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].output_tokens, 42);
    assert_eq!(take_skip_counts().lines, 1);
}
