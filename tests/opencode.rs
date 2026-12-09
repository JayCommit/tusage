mod common;

use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::collectors::opencode;

#[test]
fn anthropic_messages_use_the_claude_provider() {
    let dir = tempdir().unwrap();
    let oc_dir = dir.path().join("storage").join("message").join("ses_1");
    std::fs::create_dir_all(&oc_dir).unwrap();
    std::fs::write(
        oc_dir.join("msg_1.json"),
        r#"{"id":"msg_1","sessionID":"ses_1","providerID":"anthropic","modelID":"claude-sonnet-4","time":{"created":1740000000000},"cost":0.05,"tokens":{"input":3000,"output":900,"reasoning":200,"cache":{"read":10000,"write":1500}}}"#,
    )
    .unwrap();
    let oc_evs = opencode::collect_path(dir.path()).unwrap();
    assert_eq!(oc_evs.len(), 1);
    assert_eq!(oc_evs[0].provider, "claude");
}

fn message(session: &str, provider: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "id": "msg_demo", "sessionID": session, "providerID": provider, "modelID": model,
        "time": {"created": 1740000000000_u64},
        "tokens": {"input": 300, "output": 90, "cache": {"read": 100, "write": 15}}
    })
}

#[test]
fn copied_messages_keep_ids_scoped_to_the_session() {
    let dir = tempdir().unwrap();
    let first = message("ses_demo_a", "anthropic", "claude-sonnet-4").to_string();
    write_fixture(
        dir.path(),
        "storage/message/ses_demo_a/msg_demo.json",
        &first,
    );
    write_fixture(
        dir.path(),
        "backup/message/ses_demo_a/msg_demo.json",
        &first,
    );
    write_fixture(
        dir.path(),
        "storage/message/ses_demo_b/msg_demo.json",
        message("ses_demo_b", "openai", "gpt-4o").to_string(),
    );

    let events = opencode::collect_path(dir.path()).unwrap();
    assert_sessions(
        &events,
        &[("ses_demo_a", "claude-sonnet-4"), ("ses_demo_b", "gpt-4o")],
    );
    assert_duplicate_is_skipped(&events, "opencode");
}

#[test]
fn incomplete_message_file_does_not_hide_valid_messages() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    write_fixture(
        dir.path(),
        "storage/message/ses_demo_a/msg_interrupted.json",
        r#"{"tokens":{"#,
    );
    write_fixture(
        dir.path(),
        "storage/message/ses_demo_a/msg_demo.json",
        message("ses_demo_a", "anthropic", "claude-sonnet-4").to_string(),
    );

    let events = opencode::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 300);
    assert_eq!(take_skip_counts().files, 1);
}
