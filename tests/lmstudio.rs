mod common;

use common::{assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::collectors::lmstudio;

#[test]
fn assistant_version_supplies_reported_usage() {
    let dir = tempdir().unwrap();
    let lms_file = dir.path().join("demo.conversation.json");
    std::fs::write(
        &lms_file,
        r#"{"name":"Local Qwen","createdAt":1740000000000,"messages":[{"versions":[{"role":"assistant","senderInfo":{"senderName":"qwen2.5-coder-32b"},"stats":{"promptTokensCount":800,"predictedTokensCount":320}}]}]}"#,
    )
    .unwrap();
    assert_eq!(lmstudio::collect_path(&lms_file).unwrap().len(), 1);
}

fn assistant_version(model: &str, output_tokens: u64) -> serde_json::Value {
    serde_json::json!({
        "role": "assistant", "senderInfo": {"senderName": model},
        "stats": {"promptTokensCount": 80, "predictedTokensCount": output_tokens}
    })
}

fn conversation(versions: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({
        "name": "Alex's parser demo", "createdAt": 1740000000000_u64,
        "messages": [{"versions": versions}]
    })
}

#[test]
fn regenerated_reply_versions_only_count_the_latest_reply() {
    let dir = tempdir().unwrap();
    let draft = assistant_version("qwen2.5-coder-32b", 15);
    let final_reply = assistant_version("qwen2.5-coder-32b", 32);
    write_fixture(
        dir.path(),
        "demo-a.json",
        conversation(&[draft.clone(), draft, final_reply]).to_string(),
    );
    write_fixture(
        dir.path(),
        "demo-b.json",
        conversation(&[assistant_version("llama-3.2", 20)]).to_string(),
    );

    let events = lmstudio::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 2);
    assert_sessions(
        &events,
        &[("demo-a", "qwen2.5-coder-32b"), ("demo-b", "llama-3.2")],
    );
    assert_eq!(
        events
            .iter()
            .find(|event| event.model == "qwen2.5-coder-32b")
            .unwrap()
            .output_tokens,
        32
    );
}

#[test]
fn incomplete_conversation_file_does_not_hide_other_conversations() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    write_fixture(dir.path(), "interrupted.json", r#"{"messages":["#);
    write_fixture(
        dir.path(),
        "demo-a.json",
        conversation(&[assistant_version("qwen2.5-coder-32b", 32)]).to_string(),
    );

    let events = lmstudio::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].output_tokens, 32);
    assert_eq!(take_skip_counts().files, 1);
}
