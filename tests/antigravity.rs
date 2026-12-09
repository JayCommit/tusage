mod common;

use common::{assert_sessions, write_fixture};
use rusqlite::Connection;
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::{collectors::antigravity, model::TokenAccuracy};

#[test]
fn brain_logs_capture_reported_usage_and_estimate_text() {
    let dir = tempdir().unwrap();
    let ag_logs = dir
        .path()
        .join("brain")
        .join("conv-uuid-1")
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&ag_logs).unwrap();
    std::fs::write(
        ag_logs.join("transcript.jsonl"),
        concat!(
            r#"{"timestamp":"2026-12-01T12:00:00Z","model":"gemini-3-pro","usageMetadata":{"promptTokenCount":9000,"candidatesTokenCount":1200,"cachedContentTokenCount":6000,"thoughtsTokenCount":300}}"#, "\n",
            r#"{"timestamp":"2026-12-01T12:01:00Z","type":"USER_MESSAGE","content":"Build a Rust CLI for token tracking"}"#, "\n",
        ),
    )
    .unwrap();
    std::fs::write(
        ag_logs.join("extra_events.jsonl"),
        r#"{"timestamp":"2026-12-01T12:02:00Z","role":"model","content":"Here is the refactored architecture."}"#,
    )
    .unwrap();
    let ag_evs = antigravity::collect_path(&dir.path().join("brain")).unwrap();
    assert_eq!(ag_evs.len(), 3);
    assert!(ag_evs
        .iter()
        .any(|e| e.accuracy == TokenAccuracy::Exact && e.input_tokens == 3000));
    assert!(ag_evs.iter().any(|e| e.accuracy == TokenAccuracy::Estimated
        && e.input_tokens > 0
        && e.output_tokens == 0));
    assert!(ag_evs.iter().any(|e| e.accuracy == TokenAccuracy::Estimated
        && e.output_tokens > 0
        && e.input_tokens == 0));
    let ag_ids: std::collections::HashSet<&str> = ag_evs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ag_ids.len(), 3);
}

#[test]
fn exact_conversation_db_supersedes_brain_transcripts() {
    let dir = tempdir().unwrap();
    let ag_root = dir.path().join("antigravity");
    let conv_dir = ag_root.join("conversations");
    let brain_logs = ag_root
        .join("brain")
        .join("conv-proto-1")
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&conv_dir).unwrap();
    std::fs::create_dir_all(&brain_logs).unwrap();

    // field 1 -> { 19: model, 4: usage { 2: in, 3: out, 5: cached, 9: reasoning, 10: visible } }
    let mut usage_pb = Vec::new();
    encode_varint_field(2, 50_000, &mut usage_pb);
    encode_varint_field(3, 1_500, &mut usage_pb);
    encode_varint_field(5, 35_000, &mut usage_pb);
    encode_varint_field(9, 400, &mut usage_pb);
    encode_varint_field(10, 1_100, &mut usage_pb);

    let mut meta_inner = Vec::new();
    encode_bytes_field(19, b"gemini-4-hydrogen-high", &mut meta_inner);
    encode_bytes_field(4, &usage_pb, &mut meta_inner);

    let mut top_pb = Vec::new();
    encode_bytes_field(1, &meta_inner, &mut top_pb);

    let db_path = conv_dir.join("conv-proto-1.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute(
        "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gen_metadata (idx, data) VALUES (0, ?1)",
        rusqlite::params![&top_pb[..]],
    )
    .unwrap();
    drop(conn);

    std::fs::write(
        brain_logs.join("transcript.jsonl"),
        r#"{"role":"user","content":"Should not double count when exact db exists"}"#,
    )
    .unwrap();

    let ag_db_evs = antigravity::collect_path(&conv_dir).unwrap();
    assert_eq!(ag_db_evs.len(), 1);
    assert_eq!(ag_db_evs[0].accuracy, TokenAccuracy::Exact);
    assert_eq!(ag_db_evs[0].model, "gemini-4-hydrogen-high");
    assert_eq!(ag_db_evs[0].input_tokens, 15_000);
    assert_eq!(ag_db_evs[0].cache_read_tokens, 35_000);
    assert_eq!(ag_db_evs[0].output_tokens, 1_100);
    assert_eq!(ag_db_evs[0].reasoning_tokens, 400);
    assert!(ag_db_evs[0].cost_usd.unwrap_or(0.0) > 0.0);

    let ag_brain_evs = antigravity::collect_path(&ag_root.join("brain")).unwrap();
    assert_eq!(ag_brain_evs.len(), 0);
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn encode_varint_field(field: u64, val: u64, out: &mut Vec<u8>) {
    encode_varint(field << 3, out);
    encode_varint(val, out);
}

fn encode_bytes_field(field: u64, data: &[u8], out: &mut Vec<u8>) {
    encode_varint((field << 3) | 2, out);
    encode_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn usage_line(model: &str) -> serde_json::Value {
    serde_json::json!({
        "timestamp": "2026-12-01T12:00:00Z",
        "model": model,
        "usageMetadata": {"promptTokenCount": 800, "candidatesTokenCount": 32}
    })
}

#[test]
fn conversation_log_ids_survive_snapshot_replay() {
    let dir = tempdir().unwrap();
    let brain = dir.path().join("brain");
    write_fixture(
        &brain,
        "demo-a/.system_generated/logs/transcript.jsonl",
        usage_line("gemini-3-pro").to_string(),
    );
    write_fixture(
        &brain,
        "demo-b/.system_generated/logs/transcript.jsonl",
        usage_line("gemini-2.5-flash").to_string(),
    );
    let events = antigravity::collect_path(&brain).unwrap();
    assert_eq!(events.len(), 2);
    assert_sessions(
        &events,
        &[("demo-a", "gemini-3-pro"), ("demo-b", "gemini-2.5-flash")],
    );

    let replay = write_fixture(
        dir.path(),
        "backup/brain/demo-a/.system_generated/logs/transcript.jsonl",
        usage_line("gemini-3-pro").to_string(),
    );
    let replayed = antigravity::collect_path(&replay).unwrap();
    assert_eq!(replayed.len(), 1);
    assert_eq!(
        replayed[0].id,
        events
            .iter()
            .find(|event| event.model == "gemini-3-pro")
            .unwrap()
            .id
    );
}

#[test]
fn malformed_transcript_line_does_not_hide_usage_metadata() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let usage = usage_line("gemini-3-pro");
    write_fixture(
        dir.path(),
        "brain/demo-a/.system_generated/logs/transcript.jsonl",
        format!("{{\"model\":\n{usage}"),
    );

    let events = antigravity::collect_path(&dir.path().join("brain")).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 800);
    assert_eq!(take_skip_counts().lines, 1);
}
