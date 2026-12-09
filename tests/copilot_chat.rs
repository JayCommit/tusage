mod common;

use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::collectors::copilot_chat;

#[test]
fn jsonl_request_patches_capture_prompt_and_response() {
    let dir = tempdir().unwrap();
    let cs_dir = dir.path().join("chatSessions");
    std::fs::create_dir_all(&cs_dir).unwrap();
    std::fs::write(
        cs_dir.join("sess2.jsonl"),
        concat!(
            r#"{"kind":0,"v":{"sessionId":"cp-jsonl-1","creationDate":1770000000000,"requests":[]}}"#, "\n",
            r#"{"kind":2,"k":["requests"],"v":[{"requestId":"r1","modelId":"copilot/claude-sonnet-4","message":{"text":"Explain async Rust"},"response":[{"value":"Async Rust uses state machines generated from Future traits."}]}]}"#, "\n",
        ),
    )
    .unwrap();
    let cp_evs = copilot_chat::collect_path(&cs_dir).unwrap();
    assert_eq!(cp_evs.len(), 1);
    assert_eq!(cp_evs[0].source, "copilot-chat");
    assert!(cp_evs[0].input_tokens > 0 && cp_evs[0].output_tokens > 0);
}

fn request_patch(model: &str) -> serde_json::Value {
    serde_json::json!({
        "kind": 2, "k": ["requests"], "v": [{
            "requestId": "request-demo",
            "modelId": model,
            "usage": {"prompt_tokens": 95, "completion_tokens": 20}
        }]
    })
}

fn session_header(session: &str) -> serde_json::Value {
    serde_json::json!({"kind": 0, "v": {"sessionId": session, "creationDate": 1770000000000_u64, "requests": []}})
}

#[test]
fn repeated_request_patches_keep_ids_scoped_to_the_session() {
    let dir = tempdir().unwrap();
    let first = session_header("demo-a");
    let second = session_header("demo-b");
    let patch = request_patch("copilot/claude-sonnet-4");
    let other = request_patch("copilot/gpt-4o");
    write_fixture(
        dir.path(),
        "chatSessions/demo-a.jsonl",
        format!("{first}\n{patch}\n{patch}"),
    );
    write_fixture(
        dir.path(),
        "chatSessions/demo-b.jsonl",
        format!("{second}\n{other}"),
    );

    let events = copilot_chat::collect_path(&dir.path().join("chatSessions")).unwrap();
    assert_sessions(
        &events,
        &[
            ("demo-a", "copilot/claude-sonnet-4"),
            ("demo-b", "copilot/gpt-4o"),
        ],
    );
    assert_duplicate_is_skipped(&events, "copilot-chat");
}

#[test]
fn truncated_patch_does_not_hide_later_requests() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let header = session_header("demo-a");
    let patch = request_patch("copilot/gpt-4o");
    let path = write_fixture(
        dir.path(),
        "demo-a.jsonl",
        format!("{header}\n{{\"kind\":\n{patch}"),
    );

    let events = copilot_chat::collect_path(&path).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 95);
    assert_eq!(take_skip_counts().lines, 1);
}
