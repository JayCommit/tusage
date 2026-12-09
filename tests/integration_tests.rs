use rusqlite::Connection;
use std::io::Write;
use std::path::PathBuf;
use tempfile::tempdir;
use tusage::collectors::{
    aider, antigravity, claude_code, cline_roo, codex_cli, continue_dev, copilot_chat, cursor,
    downloads,
    exports::{self, ExportFormat},
    gemini_cli, grok_build, llm_cli, lmstudio, opencode,
};
use tusage::db::{Database, GroupBy};
use tusage::discovery::{self, ApiProvider};
use tusage::model::{QueryFilter, TokenAccuracy};
use tusage::report::{csv_json, html, terminal};

fn sample_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name)
}

#[test]
fn test_all_sample_collectors_and_deduplication() {
    let mut db = Database::open_in_memory().unwrap();

    let cc = claude_code::collect_path(&sample_path("claude_code_session.jsonl")).unwrap();
    assert_eq!(cc.len(), 2);
    assert!(cc.iter().all(|e| e.accuracy == TokenAccuracy::Exact));
    let st = db.insert_events("claude-code", &cc).unwrap();
    assert_eq!(st.inserted, 2);
    let st2 = db.insert_events("claude-code", &cc).unwrap();
    assert_eq!(st2.inserted, 0);
    assert_eq!(st2.skipped_duplicates, 2);

    let (src, gpt) = exports::import_export(
        &sample_path("chatgpt_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    assert_eq!(src, "chatgpt-export");
    assert_eq!(gpt.len(), 2);
    assert!(gpt.iter().all(|e| e.accuracy == TokenAccuracy::Estimated));
    db.insert_events(&src, &gpt).unwrap();

    let (src, cw) = exports::import_export(
        &sample_path("claude_web_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    assert_eq!(src, "claude-web-export");
    assert_eq!(cw.len(), 2);
    db.insert_events(&src, &cw).unwrap();

    let (src, grok) =
        exports::import_export(&sample_path("grok_export.json"), ExportFormat::Auto).unwrap();
    assert_eq!(src, "grok-export");
    assert_eq!(grok.len(), 2);
    db.insert_events(&src, &grok).unwrap();

    let (src, gem_t) =
        exports::import_export(&sample_path("gemini_takeout.json"), ExportFormat::Auto).unwrap();
    assert_eq!(src, "gemini-takeout");
    assert_eq!(gem_t.len(), 1);
    assert!(gem_t[0].title.is_none());
    db.insert_events(&src, &gem_t).unwrap();

    let gem_cli = gemini_cli::collect_path(&sample_path("gemini_cli_session.json")).unwrap();
    assert_eq!(gem_cli.len(), 1);
    assert_eq!(gem_cli[0].accuracy, TokenAccuracy::Exact);
    assert_eq!(gem_cli[0].input_tokens, 2400);
    assert_eq!(gem_cli[0].cache_read_tokens, 1800);
    assert_eq!(gem_cli[0].total_tokens(), 4200 + 950 + 420);
    db.insert_events("gemini-cli", &gem_cli).unwrap();

    let codex = codex_cli::collect_path(&sample_path("codex_session.jsonl")).unwrap();
    assert_eq!(codex.len(), 1);
    assert_eq!(codex[0].model, "o3-mini");
    assert_eq!(codex[0].input_tokens, 3100);
    assert_eq!(codex[0].cache_read_tokens, 2000);
    assert_eq!(codex[0].output_tokens, 240);
    assert_eq!(codex[0].reasoning_tokens, 640);
    assert_eq!(codex[0].total_tokens(), 5100 + 880);
    assert!(codex[0].cost_usd.unwrap_or(0.0) > 0.0);
    db.insert_events("codex-cli", &codex).unwrap();

    let cur_csv = cursor::collect_path(&sample_path("cursor_usage.csv")).unwrap();
    assert_eq!(cur_csv.len(), 2);
    assert_eq!(cur_csv[0].accuracy, TokenAccuracy::Exact);
    assert_eq!(cur_csv[0].input_tokens, 3400);
    assert_eq!(cur_csv[0].cache_write_tokens, 1200);
    assert_eq!(cur_csv[0].cache_read_tokens, 24000);
    assert_eq!(cur_csv[0].output_tokens, 1150);
    db.insert_events("cursor-csv", &cur_csv).unwrap();

    let filter = QueryFilter::default();
    let by_provider = db.aggregate_by(GroupBy::Provider, &filter).unwrap();
    let providers: Vec<&str> = by_provider.iter().map(|r| r.key.as_str()).collect();
    assert!(providers.contains(&"claude"));
    assert!(providers.contains(&"openai"));
    assert!(providers.contains(&"grok"));
    assert!(providers.contains(&"gemini"));
    assert!(providers.contains(&"cursor"));

    let totals = db.totals(&filter).unwrap();
    assert_eq!(totals.events, 13);

    let table_str = terminal::render_summary_table("Test", &by_provider, &totals);
    assert!(table_str.contains("claude"));

    let dir = tempdir().unwrap();
    let html_path = dir.path().join("report.html");
    let csv_path = dir.path().join("events.csv");
    let json_path = dir.path().join("events.json");

    let by_source = db.aggregate_by(GroupBy::Source, &filter).unwrap();
    let by_model = db.aggregate_by(GroupBy::Model, &filter).unwrap();
    let by_month = db.aggregate_by(GroupBy::Month, &filter).unwrap();
    html::export_html(
        &totals,
        &by_provider,
        &by_source,
        &by_model,
        &by_month,
        &html_path,
    )
    .unwrap();
    assert!(std::fs::read_to_string(&html_path)
        .unwrap()
        .contains("tusage"));

    let all_events = db.query_events(&filter).unwrap();
    csv_json::export_csv(&all_events, &csv_path).unwrap();
    csv_json::export_json(&all_events, &json_path).unwrap();
    assert!(std::fs::read_to_string(&csv_path).unwrap().lines().count() >= 14);
    assert!(std::fs::read_to_string(&json_path)
        .unwrap()
        .contains("grok-export"));
}

#[test]
fn test_codex_reemit_dedup_and_parser_version_refresh() {
    let dir = tempdir().unwrap();
    let codex_file = dir.path().join("rollout-test.jsonl");
    std::fs::write(
        &codex_file,
        concat!(
            r#"{"type":"session_meta","timestamp":"2026-06-01T10:00:00Z","payload":{"id":"sess-cx","cwd":"/work"}}"#, "\n",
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

    let mut db = Database::open_in_memory().unwrap();
    db.insert_events("codex-cli", &evs).unwrap();
    let (_, gpt) = exports::import_export(
        &sample_path("chatgpt_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    db.insert_events("chatgpt-export", &gpt).unwrap();

    let refreshed = db.ensure_parser_version().unwrap();
    assert!(refreshed);
    let remaining = db.query_events(&QueryFilter::default()).unwrap();
    assert_eq!(remaining.len(), 2, "manual export rows must be preserved");
    assert!(!db.ensure_parser_version().unwrap());
}

#[test]
fn test_cursor_blob_vscdb_transcripts_and_zip_export() {
    let dir = tempdir().unwrap();

    let vscdb_path = dir.path().join("state.vscdb");
    let conn = Connection::open(&vscdb_path).unwrap();
    conn.execute(
        "CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value BLOB)",
        [],
    )
    .unwrap();
    let blob_payload = br#"{"type":2,"modelInfo":{"modelName":"claude-3.7-sonnet"},"createdAt":1740000000000,"tokenCount":{"inputTokens":1200,"outputTokens":450}}"#;
    conn.execute(
        "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
        rusqlite::params!["bubbleId:comp-1:b-1", &blob_payload[..]],
    )
    .unwrap();
    drop(conn);

    let events = cursor::collect_path(&vscdb_path).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 1200);
    assert_eq!(events[0].output_tokens, 450);
    assert_eq!(events[0].accuracy, TokenAccuracy::Exact);

    let tr_dir = dir
        .path()
        .join("projects")
        .join("proj1")
        .join("agent-transcripts");
    std::fs::create_dir_all(&tr_dir).unwrap();
    std::fs::write(
        tr_dir.join("sess-a.jsonl"),
        r#"{"role":"user","timestamp":"2026-05-01T10:00:00Z","content":"Refactor this module to be DRY"}"#,
    )
    .unwrap();
    let tr_evs = cursor::collect_path(&dir.path().join("projects")).unwrap();
    assert_eq!(tr_evs.len(), 1);
    assert_eq!(tr_evs[0].source, "cursor-agent");

    let zip_path = dir.path().join("chatgpt_export.zip");
    let file = std::fs::File::create(&zip_path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("conversations.json", options).unwrap();
    let sample_bytes = std::fs::read(sample_path("chatgpt_conversations.json")).unwrap();
    zip.write_all(&sample_bytes).unwrap();
    zip.finish().unwrap();

    let (src, zip_events) = exports::import_export(&zip_path, ExportFormat::Auto).unwrap();
    assert_eq!(src, "chatgpt-export");
    assert_eq!(zip_events.len(), 2);
}

#[test]
fn test_grok_build_antigravity_and_copilot_jsonl() {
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

    let grok_auth = dir.path().join("grok_oauth.json");
    std::fs::write(
        &grok_auth,
        r#"{"access_token":"eyJhbGciOiJIUzI1NiJ9.fake.sig"}"#,
    )
    .unwrap();
    assert!(discovery::json_has_auth_token(&grok_auth));
    let empty_auth = dir.path().join("empty_auth.json");
    std::fs::write(&empty_auth, r#"{}"#).unwrap();
    assert!(!discovery::json_has_auth_token(&empty_auth));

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

#[test]
fn test_new_cli_harnesses_and_ide_extensions() {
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

    let cline_task = dir.path().join("tasks").join("1740000001");
    std::fs::create_dir_all(&cline_task).unwrap();
    std::fs::write(
        cline_task.join("ui_messages.json"),
        r#"[{"ts":1740000001000,"say":"api_req_started","text":"{\"model\":\"claude-3-7-sonnet\",\"tokensIn\":2200,\"tokensOut\":600,\"cacheWrites\":800,\"cacheReads\":9000,\"cost\":0.03}"}]"#,
    )
    .unwrap();
    let cline_evs = cline_roo::collect_path(&dir.path().join("tasks"), "cline").unwrap();
    assert_eq!(cline_evs.len(), 1);

    let llm_db = dir.path().join("logs.db");
    let conn = Connection::open(&llm_db).unwrap();
    conn.execute(
        "CREATE TABLE responses (id TEXT, model TEXT, prompt TEXT, response TEXT, conversation_id TEXT, datetime_utc TEXT, input_tokens INTEGER, output_tokens INTEGER)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO responses VALUES ('r1','gpt-4o','hi','hello','c1','2026-03-01T12:00:00Z',150,420)",
        [],
    )
    .unwrap();
    drop(conn);
    let llm_evs = llm_cli::collect_path(&llm_db).unwrap();
    assert_eq!(llm_evs.len(), 1);

    let cont_file = dir.path().join("tokens_generated.jsonl");
    std::fs::write(
        &cont_file,
        r#"{"timestamp":"2026-03-02T08:00:00Z","model":"claude-3-5-sonnet","promptTokens":1400,"generatedTokens":310}"#,
    )
    .unwrap();
    let cont_evs = continue_dev::collect_path(&cont_file).unwrap();
    assert_eq!(cont_evs.len(), 1);

    let aider_jsonl = dir.path().join(".aider.analytics.jsonl");
    std::fs::write(
        &aider_jsonl,
        r#"{"time":"2026-03-03T10:00:00Z","properties":{"main_model":"gpt-4o","prompt_tokens":2000,"completion_tokens":500,"cost":0.01}}"#,
    )
    .unwrap();
    assert_eq!(aider::collect_path(&aider_jsonl).unwrap().len(), 1);

    let aider_md = dir.path().join(".aider.chat.history.md");
    std::fs::write(
        &aider_md,
        "# aider chat started at 2026-03-04 09:30:00\n#### Refactor the parser\nSure, here is the refactored parser implementation.\n",
    )
    .unwrap();
    assert_eq!(aider::collect_path(&aider_md).unwrap().len(), 1);

    let lms_file = dir.path().join("demo.conversation.json");
    std::fs::write(
        &lms_file,
        r#"{"name":"Local Qwen","createdAt":1740000000000,"messages":[{"versions":[{"role":"assistant","senderInfo":{"senderName":"qwen2.5-coder-32b"},"stats":{"promptTokensCount":800,"predictedTokensCount":320}}]}]}"#,
    )
    .unwrap();
    assert_eq!(lmstudio::collect_path(&lms_file).unwrap().len(), 1);
}

#[test]
fn test_cribl_style_credential_and_downloads_discovery() {
    let dir = tempdir().unwrap();

    let codex_auth = dir.path().join("auth.json");
    std::fs::write(
        &codex_auth,
        r#"{"OPENAI_API_KEY": "sk-proj-fake-standard-key-123456"}"#,
    )
    .unwrap();

    let opencode_auth = dir.path().join("opencode_auth.json");
    std::fs::write(
        &opencode_auth,
        r#"{"anthropic": {"type": "api", "key": "sk-ant-admin-fake-admin-key-999999"}, "openrouter": {"type": "api", "key": "sk-or-v1-fake-router-key-777777"}}"#,
    )
    .unwrap();

    let files = vec![
        ("codex-cli".to_string(), codex_auth),
        ("opencode".to_string(), opencode_auth),
    ];
    let creds = discovery::discover_credentials(&files);

    let ant = creds
        .iter()
        .find(|c| c.provider == ApiProvider::Anthropic && c.origin.contains("opencode"))
        .expect("should discover anthropic admin key");
    assert!(ant.is_admin_key);
    let dbg = format!("{:?}", ant);
    assert!(!dbg.contains("sk-ant-admin-fake"));
    assert!(dbg.contains("<redacted>"));

    let dl = dir.path().join("Downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::copy(
        sample_path("chatgpt_conversations.json"),
        dl.join("chatgpt_conversations.json"),
    )
    .unwrap();
    std::fs::copy(
        sample_path("cursor_usage.csv"),
        dl.join("cursor-usage-export.csv"),
    )
    .unwrap();

    let cands = downloads::find_candidate_exports(&dl);
    assert_eq!(cands.len(), 2);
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

#[test]
fn test_grok_chat_history_and_antigravity_gen_metadata_db() {
    let dir = tempdir().unwrap();

    let g_sess = dir
        .path()
        .join(".grok")
        .join("sessions")
        .join("C%3A%5CUsers%5Cdev")
        .join("01a1999b-test");
    std::fs::create_dir_all(&g_sess).unwrap();
    std::fs::write(
        g_sess.join("summary.json"),
        r#"{"info":{"id":"01a1999b-test","cwd":"C:\\Users\\dev"},"current_model_id":"grok-4.5-build","created_at":"2026-12-05T14:00:00Z","session_summary":"Build Rust CLI"}"#,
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

    assert_eq!(tusage::report::format_usd(2881.43), "$2,881.43");
}

#[test]
fn test_html_xss_and_csv_formula_injection_sanitization() {
    use chrono::Utc;
    use tusage::model::{AggregateRow, SourceKind, UsageEvent};

    let dir = tempdir().unwrap();

    let totals = AggregateRow {
        key: "TOTAL".to_string(),
        events: 1,
        input_tokens: 1000,
        output_tokens: 500,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        total_tokens: 1500,
        exact_tokens: 1500,
        estimated_tokens: 0,
        cost_usd: 1234.56,
    };
    let malicious_row = AggregateRow {
        key: "evil</script><script>alert(1)</script>&test".to_string(),
        ..totals.clone()
    };
    let html_path = dir.path().join("xss_test.html");
    html::export_html(
        &totals,
        std::slice::from_ref(&malicious_row),
        std::slice::from_ref(&malicious_row),
        std::slice::from_ref(&malicious_row),
        std::slice::from_ref(&malicious_row),
        &html_path,
    )
    .unwrap();
    let html_content = std::fs::read_to_string(&html_path).unwrap();
    assert!(
        !html_content.contains("</script><script>alert(1)</script>"),
        "raw </script> breakout must never appear in HTML report"
    );
    assert!(html_content.contains("\\u003c/script\\u003e"));
    assert!(html_content.contains("\\u0026test"));

    let ev = UsageEvent {
        id: "csv-inj-1".to_string(),
        timestamp: Utc::now(),
        provider: "openai".to_string(),
        source: "test".to_string(),
        source_kind: SourceKind::LocalLog,
        model: "@SUM(A1:A2)".to_string(),
        input_tokens: 100,
        output_tokens: 50,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        cost_usd: Some(0.01),
        accuracy: TokenAccuracy::Exact,
        session_id: Some("-1+1".to_string()),
        project: Some("+cmd|' /C calc'!A0".to_string()),
        title: Some("=HYPERLINK(\"http://evil\")".to_string()),
    };
    let csv_path = dir.path().join("formula.csv");
    csv_json::export_csv(&[ev], &csv_path).unwrap();
    let csv_content = std::fs::read_to_string(&csv_path).unwrap();
    assert!(csv_content.contains("'@SUM(A1:A2)"));
    assert!(csv_content.contains("'-1+1"));
    assert!(csv_content.contains("'+cmd|' /C calc'!A0"));
    assert!(csv_content.contains("'=HYPERLINK("));
}

#[test]
fn test_cursor_csv_rejects_unrelated_usage_csv() {
    let dir = tempdir().unwrap();
    let fake_csv = dir.path().join("electricity_usage.csv");
    std::fs::write(
        &fake_csv,
        "date,kwh,total,cost\n2026-01-01,12,45.00,6.50\n2026-01-02,15,52.00,7.20\n",
    )
    .unwrap();

    let evs = cursor::collect_path(&fake_csv).unwrap();
    assert!(
        evs.is_empty(),
        "unrelated CSV with bare 'total' column must not be parsed as Cursor billing data"
    );
}

#[test]
fn test_api_page_parsers_offline() {
    use chrono::Utc;
    use serde_json::json;
    use tusage::collectors::apis;

    let openai_json = json!({
        "data": [{
            "start_time": 1765000000,
            "results": [
                {
                    "model": "gpt-4o",
                    "project_id": "proj_alpha",
                    "input_tokens": 10000,
                    "input_cached_tokens": 6000,
                    "output_tokens": 1500
                },
                {
                    "model": "gpt-4o",
                    "project_id": "proj_beta",
                    "input_tokens": 5000,
                    "input_cached_tokens": 2000,
                    "output_tokens": 800
                }
            ]
        }]
    });
    let oa_evs = apis::parse_openai_usage_page(&openai_json, Utc::now());
    assert_eq!(oa_evs.len(), 2);
    assert_ne!(
        oa_evs[0].id, oa_evs[1].id,
        "distinct project_ids must produce distinct IDs"
    );
    assert_eq!(oa_evs[0].input_tokens, 4000);
    assert_eq!(oa_evs[0].cache_read_tokens, 6000);
    assert_eq!(oa_evs[0].output_tokens, 1500);
    assert_eq!(oa_evs[0].total_tokens(), 11500);
    assert_eq!(oa_evs[0].project.as_deref(), Some("proj_alpha"));

    let anthropic_json = json!({
        "data": [{
            "starting_at": "2026-12-01T00:00:00Z",
            "results": [{
                "model": "claude-sonnet-4-20250514",
                "uncached_input_tokens": 3000,
                "output_tokens": 900,
                "cache_read_input_tokens": 12000,
                "cache_creation": {
                    "ephemeral_5m_input_tokens": 500,
                    "ephemeral_1h_input_tokens": 250
                }
            }]
        }]
    });
    let ant_evs = apis::parse_anthropic_usage_page(&anthropic_json, Utc::now());
    assert_eq!(ant_evs.len(), 1);
    assert_eq!(ant_evs[0].provider, "claude");
    assert_eq!(ant_evs[0].input_tokens, 3000);
    assert_eq!(ant_evs[0].cache_write_tokens, 750);
    assert_eq!(ant_evs[0].cache_read_tokens, 12000);
    assert_eq!(ant_evs[0].output_tokens, 900);
    assert!(ant_evs[0].cost_usd.unwrap_or(0.0) > 0.0);

    let or_json = json!({
        "data": [
            {
                "date": "2026-12-02",
                "model": "anthropic/claude-sonnet-4",
                "prompt_tokens": 2000,
                "completion_tokens": 600,
                "reasoning_tokens": 100,
                "usage": 0.025
            },
            {
                "date": "2026-12-02",
                "model": "x-ai/grok-4",
                "prompt_tokens": 1000,
                "completion_tokens": 400,
                "usage": 0.01
            }
        ]
    });
    let or_evs = apis::parse_openrouter_activity(&or_json);
    assert_eq!(or_evs.len(), 2);
    assert_eq!(or_evs[0].provider, "claude");
    assert_eq!(or_evs[1].provider, "grok");
}

#[test]
fn test_db_monotonic_upsert_filters_grouping_reset_and_permissions() {
    use chrono::DateTime;
    use tusage::model::{SourceKind, UsageEvent};

    let dir = tempdir().unwrap();
    let db_path = dir.path().join("secure_sub").join("usage.db");
    let mut db = Database::open(&db_path).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = std::fs::metadata(&db_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600, "SQLite DB file must be 0600 on Unix");
        let dir_mode = std::fs::metadata(db_path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "SQLite DB parent dir must be 0700 on Unix");
    }

    let ts1 = DateTime::parse_from_rfc3339("2026-11-15T10:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let ts2 = DateTime::parse_from_rfc3339("2026-12-05T15:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);

    let partial = UsageEvent {
        id: "stream-msg-1".to_string(),
        timestamp: ts1,
        provider: "claude".to_string(),
        source: "claude-code".to_string(),
        source_kind: SourceKind::LocalLog,
        model: "claude-sonnet-4".to_string(),
        input_tokens: 1000,
        output_tokens: 100,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        cost_usd: Some(0.0045),
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: None,
    };
    let final_snap = UsageEvent {
        output_tokens: 500,
        cost_usd: Some(0.0105),
        ..partial.clone()
    };
    let smaller_stale = UsageEvent {
        output_tokens: 200,
        cost_usd: Some(0.006),
        ..partial.clone()
    };
    let second_ev = UsageEvent {
        id: "openai-msg-2".to_string(),
        timestamp: ts2,
        provider: "openai".to_string(),
        source: "codex-cli".to_string(),
        source_kind: SourceKind::LocalLog,
        model: "gpt-4o".to_string(),
        input_tokens: 2000,
        output_tokens: 400,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        cost_usd: Some(0.009),
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: None,
    };

    assert_eq!(
        db.insert_events("claude-code", &[partial])
            .unwrap()
            .inserted,
        1
    );
    assert_eq!(
        db.insert_events("claude-code", &[final_snap])
            .unwrap()
            .inserted,
        1
    );
    assert_eq!(
        db.insert_events("claude-code", &[smaller_stale])
            .unwrap()
            .skipped_duplicates,
        1
    );
    db.insert_events("codex-cli", &[second_ev]).unwrap();

    let f_claude = QueryFilter {
        provider: Some("claude".to_string()),
        ..Default::default()
    };
    let claude_totals = db.totals(&f_claude).unwrap();
    assert_eq!(claude_totals.total_tokens, 1500);

    let f_dec = QueryFilter {
        since: Some(
            DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
        ),
        until: Some(
            DateTime::parse_from_rfc3339("2026-12-31T23:59:59Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
        ),
        model: Some("gpt-4o".to_string()),
        ..Default::default()
    };
    assert_eq!(db.totals(&f_dec).unwrap().events, 1);

    let all = QueryFilter::default();
    assert_eq!(db.aggregate_by(GroupBy::Day, &all).unwrap().len(), 2);
    assert_eq!(db.aggregate_by(GroupBy::Month, &all).unwrap().len(), 2);
    assert_eq!(db.aggregate_by(GroupBy::Year, &all).unwrap().len(), 1);

    let removed = db.clear_all().unwrap();
    assert_eq!(removed, 2);
    assert_eq!(db.totals(&all).unwrap().events, 0);
}

#[test]
fn test_malformed_inputs_credential_validation_and_accuracy_label() {
    use tusage::model::AggregateRow;

    let dir = tempdir().unwrap();

    let bad_json = dir.path().join("bad.json");
    std::fs::write(&bad_json, "{not valid json!!!").unwrap();
    assert!(exports::import_export(&bad_json, ExportFormat::Auto).is_err());

    let bad_zip = dir.path().join("bad.zip");
    std::fs::write(&bad_zip, b"PK\x03\x04corruptedzipbytes").unwrap();
    assert!(exports::import_export(&bad_zip, ExportFormat::Auto).is_err());

    let bad_db = dir.path().join("state.vscdb");
    std::fs::write(&bad_db, b"not a sqlite file").unwrap();
    assert!(cursor::collect_path(&bad_db).unwrap().is_empty());

    let bad_jsonl = dir.path().join("corrupt.jsonl");
    std::fs::write(&bad_jsonl, "{{broken\n{\"type\":\"assistant\"}\n").unwrap();
    assert!(claude_code::collect_path(&bad_jsonl).unwrap().is_empty());

    let yaml_cfg = dir.path().join("config.yml");
    std::fs::write(
        &yaml_cfg,
        concat!(
            "openai: https://api.openai.com/v1\n",
            "claude: claude-3-5-sonnet-20241022\n",
            "model: gpt-4o\n",
            "OPENAI_API_KEY: /path/to/key.txt\n",
            "ANTHROPIC_API_KEY: short\n",
        ),
    )
    .unwrap();
    let creds = discovery::discover_credentials(&[("test-yaml".to_string(), yaml_cfg)]);
    assert!(
        !creds.iter().any(|c| c.origin.contains("test-yaml")),
        "URLs, model names, paths, and short strings must not be harvested as API keys"
    );
    assert!(!discovery::looks_like_secret_value(
        ApiProvider::OpenAi,
        "https://api.openai.com/v1"
    ));
    assert!(!discovery::looks_like_secret_value(
        ApiProvider::Anthropic,
        "claude-sonnet-4"
    ));
    assert!(discovery::looks_like_secret_value(
        ApiProvider::OpenAi,
        "sk-proj-abc1234567890"
    ));

    let mixed_totals = AggregateRow {
        key: "TOTAL".to_string(),
        events: 100,
        input_tokens: 1_000_000,
        output_tokens: 100,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        total_tokens: 1_000_100,
        exact_tokens: 1_000_000,
        estimated_tokens: 100,
        cost_usd: 5.0,
    };
    let strip = terminal::render_kpi_strip(&mixed_totals, None);
    assert!(!strip.contains("100% exact"));
    assert!(strip.contains("99.9% exact"));
}

#[test]
fn test_cli_binary_end_to_end() {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_tusage");
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("cli_e2e.db");
    let json_out = dir.path().join("out.json");

    let ver = Command::new(bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("tusage"));

    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--sync-api"));

    let imp = Command::new(bin)
        .args([
            "--db",
            db_path.to_str().unwrap(),
            "import",
            sample_path("codex_session.jsonl").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(imp.status.success());

    let sum = Command::new(bin)
        .args([
            "--db",
            db_path.to_str().unwrap(),
            "summary",
            "--by",
            "model",
            "--since",
            "2020-01-01",
            "--until",
            "2030-12-31",
        ])
        .output()
        .unwrap();
    assert!(sum.status.success());
    assert!(String::from_utf8_lossy(&sum.stdout).contains("o3-mini"));

    let exp = Command::new(bin)
        .args([
            "--db",
            db_path.to_str().unwrap(),
            "export",
            "json",
            "--out",
            json_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(exp.status.success());
    assert!(std::fs::read_to_string(&json_out)
        .unwrap()
        .contains("o3-mini"));

    let bad_sync = Command::new(bin)
        .args(["--db", db_path.to_str().unwrap(), "sync-api", "typo"])
        .output()
        .unwrap();
    assert!(!bad_sync.status.success());

    let bad_scan = Command::new(bin)
        .args([
            "--db",
            db_path.to_str().unwrap(),
            "scan",
            "--only",
            "codex-cli",
            "--rescan",
        ])
        .output()
        .unwrap();
    assert!(!bad_scan.status.success());

    let dry_reset = Command::new(bin)
        .args(["--db", db_path.to_str().unwrap(), "reset"])
        .output()
        .unwrap();
    assert!(dry_reset.status.success());
    let db = Database::open(&db_path).unwrap();
    assert_eq!(db.totals(&QueryFilter::default()).unwrap().events, 1);
    drop(db);

    let full_reset = Command::new(bin)
        .args(["--db", db_path.to_str().unwrap(), "reset", "--yes"])
        .output()
        .unwrap();
    assert!(full_reset.status.success());
    let db = Database::open(&db_path).unwrap();
    assert_eq!(db.totals(&QueryFilter::default()).unwrap().events, 0);
}

#[test]
fn test_final_audit_regressions() {
    use chrono::Utc;
    use tusage::collectors::parse_until_timestamp_str;
    use tusage::model::{SourceKind, UsageEvent};
    use tusage::report::format_usd;

    assert_eq!(format_usd(f64::NAN), "$0.00");
    assert_eq!(format_usd(f64::INFINITY), "$0.00");
    assert_eq!(format_usd(-0.001), "$0.00");
    assert_eq!(format_usd(-12.5), "-$12.50");

    let until_end = parse_until_timestamp_str("2026-01-31").unwrap();
    assert_eq!(
        until_end.format("%Y-%m-%d %H:%M:%S").to_string(),
        "2026-01-31 23:59:59"
    );

    let dir = tempdir().unwrap();

    let ev = UsageEvent {
        id: "csv-ws-1".to_string(),
        timestamp: Utc::now(),
        provider: "openai".to_string(),
        source: "test".to_string(),
        source_kind: SourceKind::LocalLog,
        model: " =CMD()".to_string(),
        input_tokens: 10,
        output_tokens: 5,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        cost_usd: None,
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: Some("\n=HYPERLINK(\"http://evil\")".to_string()),
    };
    let csv_path = dir.path().join("ws_formula.csv");
    csv_json::export_csv(&[ev], &csv_path).unwrap();
    let csv_content = std::fs::read_to_string(&csv_path).unwrap();
    assert!(csv_content.contains("' =CMD()"));
    assert!(csv_content.contains("'\n=HYPERLINK("));

    let cursor_no_wo = dir.path().join("cursor_no_wo_cache.csv");
    std::fs::write(
        &cursor_no_wo,
        "Date,Model,Input (w/ Cache Write),Cache Read,Output Tokens,Cost\n2026-05-01T12:00:00Z,claude-sonnet-4,1500,5000,400,inf\n",
    )
    .unwrap();
    let cur_evs = cursor::collect_path(&cursor_no_wo).unwrap();
    assert_eq!(cur_evs.len(), 1);
    assert_eq!(cur_evs[0].input_tokens, 0);
    assert_eq!(cur_evs[0].cache_write_tokens, 1500);
    assert_eq!(cur_evs[0].cache_read_tokens, 5000);
    assert_eq!(cur_evs[0].output_tokens, 400);
    assert!(cur_evs[0].cost_usd.unwrap_or(0.0).is_finite());
}
