mod common;

use common::sample_database;
use jiff::Timestamp;
use tempfile::tempdir;
use tusage::{
    db::GroupBy,
    model::{AggregateRow, QueryFilter, SourceKind, TokenAccuracy, UsageEvent},
    report::{csv_json, format_usd, html, terminal},
};

#[test]
fn terminal_summary_includes_provider_names() {
    let db = sample_database();
    let filter = QueryFilter::default();
    let by_provider = db.aggregate_by(GroupBy::Provider, &filter).unwrap();
    let totals = db.totals(&filter).unwrap();
    let table_str = terminal::render_summary_table("Test", &by_provider, &totals);
    assert!(table_str.contains("claude"));
}

#[test]
fn html_report_identifies_tusage() {
    let db = sample_database();
    let filter = QueryFilter::default();
    let by_provider = db.aggregate_by(GroupBy::Provider, &filter).unwrap();
    let totals = db.totals(&filter).unwrap();
    let dir = tempdir().unwrap();
    let html_path = dir.path().join("report.html");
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
}

#[test]
fn csv_report_includes_all_sample_events() {
    let db = sample_database();
    let filter = QueryFilter::default();
    let dir = tempdir().unwrap();
    let csv_path = dir.path().join("events.csv");
    let all_events = db.query_events(&filter).unwrap();
    csv_json::export_csv(&all_events, &csv_path).unwrap();
    assert!(std::fs::read_to_string(&csv_path).unwrap().lines().count() >= 14);
}

#[test]
fn json_report_preserves_event_sources() {
    let db = sample_database();
    let filter = QueryFilter::default();
    let dir = tempdir().unwrap();
    let json_path = dir.path().join("events.json");
    let all_events = db.query_events(&filter).unwrap();
    csv_json::export_json(&all_events, &json_path).unwrap();
    assert!(std::fs::read_to_string(&json_path)
        .unwrap()
        .contains("grok-export"));
}

#[test]
fn html_escapes_script_breakout_in_group_labels() {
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
        fallback_cost_usd: 0.0,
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
}

#[test]
fn csv_escapes_formula_prefixes_in_text_fields() {
    let dir = tempdir().unwrap();
    let ev = UsageEvent {
        id: "csv-inj-1".to_string(),
        timestamp: Timestamp::now(),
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
        cost_is_fallback: false,
        accuracy: TokenAccuracy::Exact,
        session_id: Some("-1+1".to_string()),
        project: Some("+cmd|' /C calc'!A0".to_string()),
        title: Some("=HYPERLINK(\"https://example.invalid\")".to_string()),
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
fn exactness_label_does_not_round_mixed_usage_to_100_percent() {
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
        fallback_cost_usd: 0.0,
    };
    let strip = terminal::render_kpi_strip(&mixed_totals, None);
    assert!(!strip.contains("100% exact"));
    assert!(strip.contains("99.9% exact"));
}

#[test]
fn csv_escapes_formula_prefixes_after_whitespace() {
    let dir = tempdir().unwrap();
    let ev = UsageEvent {
        id: "csv-ws-1".to_string(),
        timestamp: Timestamp::now(),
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
        cost_is_fallback: false,
        accuracy: TokenAccuracy::Exact,
        session_id: None,
        project: None,
        title: Some("\n=HYPERLINK(\"https://example.invalid\")".to_string()),
    };
    let csv_path = dir.path().join("ws_formula.csv");
    csv_json::export_csv(&[ev], &csv_path).unwrap();
    let csv_content = std::fs::read_to_string(&csv_path).unwrap();
    assert!(csv_content.contains("' =CMD()"));
    assert!(csv_content.contains("'\n=HYPERLINK("));
}

#[test]
fn currency_groups_thousands() {
    assert_eq!(tusage::report::format_usd(2881.43), "$2,881.43");
}

#[test]
fn nonfinite_currency_displays_as_zero() {
    assert_eq!(format_usd(f64::NAN), "$0.00");
    assert_eq!(format_usd(f64::INFINITY), "$0.00");
}

#[test]
fn tiny_negative_currency_does_not_display_negative_zero() {
    assert_eq!(format_usd(-0.001), "$0.00");
}

#[test]
fn negative_currency_places_sign_before_dollar_symbol() {
    assert_eq!(format_usd(-12.5), "-$12.50");
}
