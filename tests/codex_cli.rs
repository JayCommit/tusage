mod common;

use common::sample_path;
use common::{assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::codex_cli;
use tusage::collectors::common::take_skip_counts;

#[test]
fn sample_rollout_splits_cached_input_and_reasoning() {
    let codex = codex_cli::collect_path(&sample_path("codex_session.jsonl")).unwrap();
    assert_eq!(codex.len(), 1);
    assert_eq!(codex[0].model, "o3-mini");
    assert_eq!(codex[0].input_tokens, 3100);
    assert_eq!(codex[0].cache_read_tokens, 2000);
    assert_eq!(codex[0].output_tokens, 240);
    assert_eq!(codex[0].reasoning_tokens, 640);
    assert_eq!(codex[0].total_tokens(), 5100 + 880);
    assert!(codex[0].cost_usd.unwrap_or(0.0) > 0.0);
}

#[test]
fn repeated_cumulative_counts_do_not_duplicate_usage() {
    let dir = tempdir().unwrap();
    let codex_file = dir.path().join("rollout-test.jsonl");
    std::fs::write(
        &codex_file,
        concat!(
            r#"{"type":"session_meta","timestamp":"2026-06-01T10:00:00Z","payload":{"id":"sess-cx","cwd":"/home/alex/projects/demo"}}"#, "\n",
            r#"{"type":"turn_context","timestamp":"2026-06-01T10:00:01Z","payload":{"model":"gpt-5.2-codex"}}"#, "\n",
            r#"{"type":"event_msg","timestamp":"2026-06-01T10:00:05Z","payload":{"type":"token_count","model":"","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":1000,"reasoning_output_tokens":400},"last_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":1000,"reasoning_output_tokens":400}}}}"#, "\n",
            r#"{"type":"event_msg","timestamp":"2026-06-01T10:00:06Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":1000,"reasoning_output_tokens":400},"last_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":1000,"reasoning_output_tokens":400}}}}"#, "\n",
            r#"{"type":"event_msg","timestamp":"2026-06-01T10:01:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":15000,"cached_input_tokens":12000,"output_tokens":1500,"reasoning_output_tokens":500},"last_token_usage":{"input_tokens":5000,"cached_input_tokens":4000,"output_tokens":500,"reasoning_output_tokens":100}}}}"#, "\n",
        ),
    )
    .unwrap();

    let evs = codex_cli::collect_path(&codex_file).unwrap();
    assert_eq!(evs.len(), 2, "re-emitted token_count event must be skipped");
    assert_eq!(evs[0].model, "gpt-5.2-codex");
    assert_eq!(evs[0].input_tokens, 2000);
    assert_eq!(evs[0].cache_read_tokens, 8000);
    assert_eq!(evs[0].output_tokens, 600);
    assert_eq!(evs[0].reasoning_tokens, 400);
    assert!(evs[0].cost_usd.unwrap_or(0.0) > 0.0);

    assert_eq!(evs[1].input_tokens, 1000);
    assert_eq!(evs[1].cache_read_tokens, 4000);
    assert_eq!(evs[1].output_tokens, 400);
    assert_eq!(evs[1].reasoning_tokens, 100);
}

#[test]
fn unknown_model_uses_openai_fallback_price() {
    let dir = tempdir().unwrap();
    let codex_alias = dir.path().join("codex-alias.jsonl");
    std::fs::write(
        &codex_alias,
        concat!(
            r#"{"type":"turn_context","timestamp":"2026-12-01T10:00:00Z","payload":{"model":"custom-openai-future-model"}}"#, "\n",
            r#"{"type":"event_msg","timestamp":"2026-12-01T10:00:10Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100000,"cached_input_tokens":50000,"output_tokens":5000,"reasoning_output_tokens":0}}}}"#, "\n",
        ),
    )
    .unwrap();
    let cx_alias_evs = codex_cli::collect_path(&codex_alias).unwrap();
    assert_eq!(cx_alias_evs.len(), 1);
    assert!(cx_alias_evs[0].cost_usd.unwrap_or(0.0) > 0.05);
}

const TOKEN_COUNT: &str = r#"{"timestamp":"2026-06-01T10:00:10Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":500,"output_tokens":30,"cached_input_tokens":250}}}}"#;

fn rollout_header(session: &str, model: &str) -> String {
    let meta = serde_json::json!({"type": "session_meta", "payload": {"id": session, "cwd": "/home/alex/projects/demo"}});
    let context = serde_json::json!({"type": "turn_context", "payload": {"model": model}});
    format!("{meta}\n{context}")
}

#[test]
fn cumulative_counts_can_match_across_distinct_rollouts() {
    let dir = tempdir().unwrap();
    let first = rollout_header("demo-a", "gpt-5.2-codex");
    let second = rollout_header("demo-b", "o3-mini");
    write_fixture(
        dir.path(),
        "rollout-demo-a.jsonl",
        format!("{first}\n{TOKEN_COUNT}\n{TOKEN_COUNT}"),
    );
    write_fixture(
        dir.path(),
        "rollout-demo-b.jsonl",
        format!("{second}\n{TOKEN_COUNT}"),
    );

    let events = codex_cli::collect_path(dir.path()).unwrap();
    assert_eq!(events.len(), 2);
    assert_sessions(
        &events,
        &[("demo-a", "gpt-5.2-codex"), ("demo-b", "o3-mini")],
    );
    assert!(events.iter().all(|event| event.total_tokens() == 530));
}

#[test]
fn truncated_rollout_line_preserves_model_context() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let header = rollout_header("demo-a", "gpt-5.2-codex");
    let path = write_fixture(
        dir.path(),
        "rollout-demo-a.jsonl",
        format!("{header}\n{{\"payload\":\n{TOKEN_COUNT}"),
    );

    let events = codex_cli::collect_path(&path).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].model, "gpt-5.2-codex");
    assert_eq!(take_skip_counts().lines, 1);
}
