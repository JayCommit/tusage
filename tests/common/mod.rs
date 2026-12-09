use std::path::PathBuf;
use tusage::{
    collectors::{
        claude_code, codex_cli, cursor,
        exports::{self, ExportFormat},
        gemini_cli,
    },
    db::Database,
};

#[allow(dead_code)]
pub fn sample_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name)
}

#[allow(dead_code)]
pub fn sample_database() -> Database {
    let mut db = Database::open_in_memory().unwrap();

    let cc = claude_code::collect_path(&sample_path("claude_code_session.jsonl")).unwrap();
    db.insert_events("claude-code", &cc).unwrap();

    let (src, gpt) = exports::import_export(
        &sample_path("chatgpt_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    db.insert_events(&src, &gpt).unwrap();

    let (src, cw) = exports::import_export(
        &sample_path("claude_web_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    db.insert_events(&src, &cw).unwrap();

    let (src, grok) =
        exports::import_export(&sample_path("grok_export.json"), ExportFormat::Auto).unwrap();
    db.insert_events(&src, &grok).unwrap();

    let (src, gem_t) =
        exports::import_export(&sample_path("gemini_takeout.json"), ExportFormat::Auto).unwrap();
    db.insert_events(&src, &gem_t).unwrap();

    let gem_cli = gemini_cli::collect_path(&sample_path("gemini_cli_session.json")).unwrap();
    db.insert_events("gemini-cli", &gem_cli).unwrap();

    let codex = codex_cli::collect_path(&sample_path("codex_session.jsonl")).unwrap();
    db.insert_events("codex-cli", &codex).unwrap();

    let cur_csv = cursor::collect_path(&sample_path("cursor_usage.csv")).unwrap();
    db.insert_events("cursor-csv", &cur_csv).unwrap();
    db
}

#[allow(dead_code)]
pub fn write_fixture(root: &std::path::Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, data).unwrap();
    path
}

#[allow(dead_code)]
pub fn assert_sessions(events: &[tusage::model::UsageEvent], expected: &[(&str, &str)]) {
    let sessions: std::collections::BTreeSet<_> = events
        .iter()
        .map(|event| (event.session_id.as_deref().unwrap(), event.model.as_str()))
        .collect();
    assert_eq!(sessions, expected.iter().copied().collect());
}

#[allow(dead_code)]
pub fn assert_duplicate_is_skipped(events: &[tusage::model::UsageEvent], source: &str) {
    assert_eq!(events.len(), 3);
    let mut db = Database::open_in_memory().unwrap();
    let stats = db.insert_events(source, events).unwrap();
    assert_eq!(stats.inserted, 2);
    assert_eq!(stats.skipped_duplicates, 1);
}
