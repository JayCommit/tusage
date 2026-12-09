mod common;

use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::cline_roo;
use tusage::collectors::common::take_skip_counts;

#[test]
fn task_ui_messages_capture_reported_usage() {
    let dir = tempdir().unwrap();
    let cline_task = dir.path().join("tasks").join("1740000001");
    std::fs::create_dir_all(&cline_task).unwrap();
    std::fs::write(
        cline_task.join("ui_messages.json"),
        r#"[{"ts":1740000001000,"say":"api_req_started","text":"{\"model\":\"claude-3-7-sonnet\",\"tokensIn\":2200,\"tokensOut\":600,\"cacheWrites\":800,\"cacheReads\":9000,\"cost\":0.03}"}]"#,
    )
    .unwrap();
    let cline_evs = cline_roo::collect_path(&dir.path().join("tasks"), "cline").unwrap();
    assert_eq!(cline_evs.len(), 1);
}

fn request(model: &str) -> serde_json::Value {
    let usage = serde_json::json!({"model": model, "tokensIn": 220, "tokensOut": 60});
    serde_json::json!({"ts": 1740000001000_u64, "say": "api_req_started", "text": usage.to_string()})
}

#[test]
fn copied_task_snapshots_keep_the_same_request_identity() {
    let dir = tempdir().unwrap();
    let first = serde_json::json!([request("claude-sonnet-4")]).to_string();
    write_fixture(dir.path(), "tasks/1740000001000/ui_messages.json", &first);
    write_fixture(dir.path(), "backup/1740000001000/ui_messages.json", &first);
    write_fixture(
        dir.path(),
        "tasks/1740000002000/ui_messages.json",
        serde_json::json!([request("gpt-4o")]).to_string(),
    );

    let events = cline_roo::collect_path(dir.path(), "roo-code").unwrap();
    assert_sessions(
        &events,
        &[
            ("1740000001000", "claude-sonnet-4"),
            ("1740000002000", "gpt-4o"),
        ],
    );
    assert_duplicate_is_skipped(&events, "roo-code");
}

#[test]
fn malformed_usage_payload_does_not_hide_later_requests() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let messages = serde_json::json!([
        {"say": "api_req_started", "text": "{\"tokensIn\":"},
        request("claude-sonnet-4")
    ]);
    let path = write_fixture(
        dir.path(),
        "tasks/1740000001000/ui_messages.json",
        messages.to_string(),
    );

    let events = cline_roo::collect_path(&path, "cline").unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 220);
    assert_eq!(take_skip_counts().lines, 1);
}
