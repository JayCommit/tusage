mod common;

use common::sample_path;
use common::{assert_duplicate_is_skipped, assert_sessions};
use std::io::Write;
use tempfile::tempdir;
use tusage::collectors::common::take_skip_counts;
use tusage::{
    collectors::exports::{self, ExportFormat},
    model::TokenAccuracy,
};

#[test]
fn chatgpt_export_estimates_message_usage() {
    let (src, gpt) = exports::import_export(
        &sample_path("chatgpt_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    assert_eq!(src, "chatgpt-export");
    assert_eq!(gpt.len(), 2);
    assert!(gpt.iter().all(|e| e.accuracy == TokenAccuracy::Estimated));
}

#[test]
fn claude_web_export_is_auto_detected() {
    let (src, cw) = exports::import_export(
        &sample_path("claude_web_conversations.json"),
        ExportFormat::Auto,
    )
    .unwrap();
    assert_eq!(src, "claude-web-export");
    assert_eq!(cw.len(), 2);
}

#[test]
fn grok_export_is_auto_detected() {
    let (src, grok) =
        exports::import_export(&sample_path("grok_export.json"), ExportFormat::Auto).unwrap();
    assert_eq!(src, "grok-export");
    assert_eq!(grok.len(), 2);
}

#[test]
fn gemini_takeout_leaves_title_unset() {
    let (src, gem_t) =
        exports::import_export(&sample_path("gemini_takeout.json"), ExportFormat::Auto).unwrap();
    assert_eq!(src, "gemini-takeout");
    assert_eq!(gem_t.len(), 1);
    assert!(gem_t[0].title.is_none());
}

#[test]
fn chatgpt_zip_reads_conversations_json() {
    let dir = tempdir().unwrap();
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
fn invalid_json_export_returns_an_error() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let bad_json = dir.path().join("bad.json");
    std::fs::write(&bad_json, "{not valid json!!!").unwrap();
    assert!(exports::import_export(&bad_json, ExportFormat::Auto).is_err());
    assert_eq!(take_skip_counts().files, 1);
}

#[test]
fn corrupt_zip_export_returns_an_error() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let bad_zip = dir.path().join("bad.zip");
    std::fs::write(&bad_zip, b"PK\x03\x04corruptedzipbytes").unwrap();
    assert!(exports::import_export(&bad_zip, ExportFormat::Auto).is_err());
    assert_eq!(take_skip_counts().files, 1);
}

fn conversation(id: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "title": "Alex's parser demo", "create_time": 1739540000,
        "default_model_slug": model, "mapping": {
            "reply": {"message": {
                "id": "reply-demo", "author": {"role": "assistant"},
                "content": {"parts": ["The parser reads JSONL records."]}
            }}
        }
    })
}

#[test]
fn repeated_chatgpt_conversations_keep_ids_scoped_to_the_conversation() {
    let dir = tempdir().unwrap();
    let first = conversation("demo-a", "gpt-4o");
    let second = conversation("demo-b", "o3-mini");
    let path = dir.path().join("conversations.json");
    std::fs::write(&path, serde_json::json!([first, second, first]).to_string()).unwrap();

    let (source, events) = exports::import_export(&path, ExportFormat::Auto).unwrap();
    assert_eq!(source, "chatgpt-export");
    assert_sessions(&events, &[("demo-a", "gpt-4o"), ("demo-b", "o3-mini")]);
    assert_duplicate_is_skipped(&events, &source);
}

#[test]
fn truncated_zip_entry_does_not_hide_valid_conversations() {
    take_skip_counts();
    let dir = tempdir().unwrap();
    let path = dir.path().join("chatgpt_export.zip");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    archive
        .start_file("interrupted/conversations.json", options)
        .unwrap();
    archive.write_all(br#"[{"mapping":"#).unwrap();
    archive
        .start_file("complete/conversations.json", options)
        .unwrap();
    let export = serde_json::json!([conversation("demo-a", "gpt-4o")]);
    archive.write_all(export.to_string().as_bytes()).unwrap();
    archive.finish().unwrap();

    let (source, events) = exports::import_export(&path, ExportFormat::Auto).unwrap();
    assert_eq!(source, "chatgpt-export");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].session_id.as_deref(), Some("demo-a"));
    assert_eq!(take_skip_counts().files, 1);
}
