mod common;

use common::{sample_database, sample_path};
use jiff::Timestamp;
use tempfile::tempdir;
use tusage::{
    collectors::{
        claude_code, codex_cli,
        exports::{self, ExportFormat},
    },
    db::{Database, GroupBy},
    model::{QueryFilter, SourceKind, TokenAccuracy, UsageEvent},
};

#[test]
fn reimporting_claude_messages_skips_duplicate_ids() {
    let mut db = Database::open_in_memory().unwrap();

    let cc = claude_code::collect_path(&sample_path("claude_code_session.jsonl")).unwrap();
    let st = db.insert_events("claude-code", &cc).unwrap();
    assert_eq!(st.inserted, 2);
    let st2 = db.insert_events("claude-code", &cc).unwrap();
    assert_eq!(st2.inserted, 0);
    assert_eq!(st2.skipped_duplicates, 2);
}

#[test]
fn sample_imports_aggregate_across_providers() {
    let db = sample_database();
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
}

#[test]
fn parser_version_refresh_preserves_manual_imports() {
    let evs = codex_cli::collect_path(&sample_path("codex_session.jsonl")).unwrap();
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

#[cfg(unix)]
#[test]
fn database_and_parent_have_private_permissions() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("secure_sub").join("usage.db");
    Database::open(&db_path).unwrap();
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

#[test]
fn newer_stream_snapshot_wins_over_stale_usage() {
    let mut db = Database::open_in_memory().unwrap();
    let partial = claude_event();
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
    db.insert_events("codex-cli", &[codex_event()]).unwrap();

    let f_claude = QueryFilter {
        provider: Some("claude".to_string()),
        ..Default::default()
    };
    let claude_totals = db.totals(&f_claude).unwrap();
    assert_eq!(claude_totals.total_tokens, 1500);
}

#[test]
fn filters_usage_by_model_and_date() {
    let db = dated_events();
    let f_dec = QueryFilter {
        since: Some("2026-12-01T00:00:00Z".parse::<Timestamp>().unwrap()),
        until: Some("2026-12-31T23:59:59Z".parse::<Timestamp>().unwrap()),
        model: Some("gpt-4o".to_string()),
        ..Default::default()
    };
    assert_eq!(db.totals(&f_dec).unwrap().events, 1);
}

#[test]
fn groups_usage_by_day_month_and_year() {
    let db = dated_events();
    let all = QueryFilter::default();
    assert_eq!(db.aggregate_by(GroupBy::Day, &all).unwrap().len(), 2);
    assert_eq!(db.aggregate_by(GroupBy::Month, &all).unwrap().len(), 2);
    assert_eq!(db.aggregate_by(GroupBy::Year, &all).unwrap().len(), 1);
}

#[test]
fn clear_all_removes_events() {
    let mut db = dated_events();
    let all = QueryFilter::default();
    let removed = db.clear_all().unwrap();
    assert_eq!(removed, 2);
    assert_eq!(db.totals(&all).unwrap().events, 0);
}

fn dated_events() -> Database {
    let mut db = Database::open_in_memory().unwrap();
    db.insert_events("claude-code", &[claude_event()]).unwrap();
    db.insert_events("codex-cli", &[codex_event()]).unwrap();
    db
}

fn claude_event() -> UsageEvent {
    UsageEvent {
        id: "stream-msg-1".to_string(),
        timestamp: "2026-11-15T10:00:00Z".parse::<Timestamp>().unwrap(),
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
        cost_is_fallback: false,
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: None,
    }
}

fn codex_event() -> UsageEvent {
    UsageEvent {
        id: "openai-msg-2".to_string(),
        timestamp: "2026-12-05T15:00:00Z".parse::<Timestamp>().unwrap(),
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
        cost_is_fallback: false,
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: None,
    }
}
