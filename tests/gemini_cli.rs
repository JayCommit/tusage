mod common;

use common::sample_path;
use common::{assert_duplicate_is_skipped, assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::{collectors::gemini_cli, model::TokenAccuracy};

#[test]
fn sample_session_excludes_cached_tokens_from_input() {
    let gem_cli = gemini_cli::collect_path(&sample_path("gemini_cli_session.json")).unwrap();
    assert_eq!(gem_cli.len(), 1);
    assert_eq!(gem_cli[0].accuracy, TokenAccuracy::Exact);
    assert_eq!(gem_cli[0].input_tokens, 2400);
    assert_eq!(gem_cli[0].cache_read_tokens, 1800);
    assert_eq!(gem_cli[0].total_tokens(), 4200 + 950 + 420);
}

fn session(id: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "sessionId": id, "startTime": "2026-06-01T10:00:00Z",
        "messages": [{
            "id": "demo-answer", "type": "gemini", "model": model,
            "tokens": {"input": 600, "output": 38, "cached": 300, "thoughts": 20}
        }]
    })
}

#[test]
fn saved_session_snapshots_keep_message_ids_scoped_to_the_session() {
    let dir = tempdir().unwrap();
    let first = session("demo-a", "gemini-2.5-pro").to_string();
    write_fixture(dir.path(), "session-demo-a.json", &first);
    write_fixture(dir.path(), "backup/session-demo-a.json", &first);
    write_fixture(
        dir.path(),
        "session-demo-b.json",
        session("demo-b", "gemini-2.5-flash").to_string(),
    );

    let events = gemini_cli::collect_path(dir.path()).unwrap();
    assert_sessions(
        &events,
        &[("demo-a", "gemini-2.5-pro"), ("demo-b", "gemini-2.5-flash")],
    );
    assert_duplicate_is_skipped(&events, "gemini-cli");
}

#[test]
fn incomplete_session_file_does_not_hide_other_sessions() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    write_fixture(dir.path(), "session-interrupted.json", r#"{"messages":["#);
    write_fixture(
        dir.path(),
        "session-demo-a.json",
        session("demo-a", "gemini-2.5-pro").to_string(),
    );

    let events = gemini_cli::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 300);
    assert_eq!(take_skip_counts().files, 1);
}
