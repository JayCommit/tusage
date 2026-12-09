mod common;

use common::{assert_sessions, write_fixture};
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::collectors::grok_build;

#[test]
fn completed_turn_converts_ticks_to_dollars() {
    let dir = tempdir().unwrap();
    let grok_sess = dir
        .path()
        .join(".grok")
        .join("sessions")
        .join("proj")
        .join("s-1");
    std::fs::create_dir_all(&grok_sess).unwrap();
    std::fs::write(
        grok_sess.join("updates.jsonl"),
        r#"{"timestamp":"2026-11-20T14:00:00Z","update":{"sessionUpdate":"turn_completed","modelUsage":{"grok-4.5-build":{"inputTokens":20000,"outputTokens":1800,"cachedReadTokens":15000,"cacheCreationTokens":1000,"reasoningTokens":600,"costUsdTicks":1250000000}}}}"#,
    )
    .unwrap();
    let gb_evs =
        grok_build::collect_grok_build(&dir.path().join(".grok").join("sessions")).unwrap();
    assert_eq!(gb_evs.len(), 1);
    assert_eq!(gb_evs[0].provider, "grok");
    assert_eq!(gb_evs[0].source, "grok-build");
    assert_eq!(gb_evs[0].model, "grok-4.5-build");
    assert_eq!(gb_evs[0].input_tokens, 4000);
    assert_eq!(gb_evs[0].cache_read_tokens, 15000);
    assert_eq!(gb_evs[0].cache_write_tokens, 1000);
    assert_eq!(gb_evs[0].output_tokens, 1200);
    assert_eq!(gb_evs[0].reasoning_tokens, 600);
    assert!((gb_evs[0].cost_usd.unwrap() - 0.125).abs() < 1e-6);
}

#[test]
fn chat_history_estimates_usage_without_exact_records() {
    let dir = tempdir().unwrap();
    let g_sess = dir
        .path()
        .join(".grok")
        .join("sessions")
        .join("C%3A%5CUsers%5Calex")
        .join("01a1999b-test");
    std::fs::create_dir_all(&g_sess).unwrap();
    std::fs::write(
        g_sess.join("summary.json"),
        r#"{"info":{"id":"01a1999b-test","cwd":"C:\\Users\\alex"},"current_model_id":"grok-4.5-build","created_at":"2026-12-05T14:00:00Z","session_summary":"Build Rust CLI"}"#,
    )
    .unwrap();
    std::fs::write(
        g_sess.join("chat_history.jsonl"),
        concat!(
            r#"{"type":"system","content":"System prompt ignored"}"#, "\n",
            r#"{"type":"user","content":"Write a Rust CLI to aggregate AI token usage across tools."}"#, "\n",
            r#"{"type":"assistant","content":"Sure! Let's build tusage with SQLite storage and zero-config discovery."}"#, "\n",
        ),
    )
    .unwrap();

    let grok_evs =
        grok_build::collect_grok_build(&dir.path().join(".grok").join("sessions")).unwrap();
    assert_eq!(grok_evs.len(), 2);
    assert_eq!(grok_evs[0].provider, "grok");
    assert_eq!(grok_evs[0].source, "grok-build");
    assert_eq!(grok_evs[0].model, "grok-4.5-build");
    assert!(grok_evs[0].input_tokens > 0 && grok_evs[0].output_tokens == 0);
    assert!(grok_evs[1].output_tokens > 0 && grok_evs[1].input_tokens == 0);
    assert!(grok_evs[1].cost_usd.unwrap_or(0.0) > 0.0);
}

fn turn(model: &str) -> serde_json::Value {
    serde_json::json!({
        "timestamp": "2026-11-20T14:00:00Z",
        "update": {"sessionUpdate": "turn_completed", "modelUsage": {
            (model): {"inputTokens": 200, "outputTokens": 30}
        }}
    })
}

#[test]
fn turn_updates_take_priority_over_repeated_usage_in_session_summary() {
    let dir = tempdir().unwrap();
    let first = turn("grok-4.5-build");
    let mut summary = first["update"].clone();
    summary["created_at"] = serde_json::json!("2026-11-20T14:00:00Z");
    write_fixture(
        dir.path(),
        "demo/session-a/updates.jsonl",
        first.to_string(),
    );
    write_fixture(
        dir.path(),
        "demo/session-a/summary.json",
        summary.to_string(),
    );
    write_fixture(
        dir.path(),
        "demo/session-b/updates.jsonl",
        turn("grok-4").to_string(),
    );

    let events = grok_build::collect_grok_build(dir.path()).unwrap();
    assert_eq!(events.len(), 2);
    assert_sessions(
        &events,
        &[("session-a", "grok-4.5-build"), ("session-b", "grok-4")],
    );
    assert!(events.iter().all(|event| event.total_tokens() == 230));
}

#[test]
fn truncated_update_does_not_hide_completed_turns() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let update = turn("grok-4.5-build");
    write_fixture(
        dir.path(),
        "demo/session-a/updates.jsonl",
        format!("{{\"update\":\n{update}"),
    );

    let events = grok_build::collect_grok_build(dir.path()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].output_tokens, 30);
    assert_eq!(take_skip_counts().lines, 1);
}
