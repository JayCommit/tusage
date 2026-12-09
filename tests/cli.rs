mod common;

use common::sample_path;
use std::process::Command;
use tempfile::tempdir;
use tusage::{collectors::parse_until_timestamp_str, db::Database, model::QueryFilter};

#[test]
fn version_identifies_binary() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let ver = Command::new(bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("tusage"));
}

#[test]
fn help_lists_api_sync_option() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--sync-api"));
}

#[test]
fn imported_rollout_appears_in_summary_and_json_export() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("cli_e2e.db");
    let json_out = dir.path().join("out.json");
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
}

#[test]
fn sync_api_rejects_unknown_provider() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("cli_e2e.db");
    let bad_sync = Command::new(bin)
        .args(["--db", db_path.to_str().unwrap(), "sync-api", "typo"])
        .output()
        .unwrap();
    assert!(!bad_sync.status.success());
}

#[test]
fn scan_rejects_rescan_after_subcommand() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("cli_e2e.db");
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
}

#[test]
fn reset_preserves_events_until_confirmed() {
    let bin = env!("CARGO_BIN_EXE_tusage");
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("cli_e2e.db");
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
fn date_only_until_includes_the_last_second_of_the_day() {
    let until_end = parse_until_timestamp_str("2026-01-31").unwrap();
    assert_eq!(
        until_end.strftime("%Y-%m-%d %H:%M:%S").to_string(),
        "2026-01-31 23:59:59"
    );
}
