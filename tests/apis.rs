mod common;

use common::{assert_duplicate_is_skipped, write_fixture};
use jiff::Timestamp;
use serde_json::json;
use tempfile::tempdir;
use tusage::collectors::apis;
use tusage::collectors::common::take_skip_counts;

#[test]
fn openai_usage_separates_projects_and_cached_input() {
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
    let oa_evs = apis::parse_openai_usage_page(&openai_json, Timestamp::now());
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
}

#[test]
fn anthropic_usage_sums_cache_creation_tiers() {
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
    let ant_evs = apis::parse_anthropic_usage_page(&anthropic_json, Timestamp::now());
    assert_eq!(ant_evs.len(), 1);
    assert_eq!(ant_evs[0].provider, "claude");
    assert_eq!(ant_evs[0].input_tokens, 3000);
    assert_eq!(ant_evs[0].cache_write_tokens, 750);
    assert_eq!(ant_evs[0].cache_read_tokens, 12000);
    assert_eq!(ant_evs[0].output_tokens, 900);
    assert!(ant_evs[0].cost_usd.unwrap_or(0.0) > 0.0);
}

#[test]
fn openrouter_activity_normalizes_model_providers() {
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
fn overlapping_usage_pages_keep_bucket_ids_scoped_to_model_and_project() {
    let dir = tempdir().unwrap();
    let demo = json!({"model": "gpt-4o", "project_id": "proj-demo", "input_tokens": 340, "output_tokens": 29});
    let sandbox = json!({"model": "o3-mini", "project_id": "proj-sandbox", "input_tokens": 220, "output_tokens": 13});
    let first = json!({"data": [{"start_time": 1765000000, "results": [demo]}]});
    let second = json!({"data": [
        {"start_time": 1765000000, "results": [demo]},
        {"start_time": 1765003600, "results": [sandbox]}
    ]});
    let first_path = write_fixture(dir.path(), "usage-page-1.json", first.to_string());
    let second_path = write_fixture(dir.path(), "usage-page-2.json", second.to_string());
    let mut events = Vec::new();
    for path in [first_path, second_path] {
        let response = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        events.extend(apis::parse_openai_usage_page(
            &response,
            Timestamp::UNIX_EPOCH,
        ));
    }

    assert_eq!(events[0].model, "gpt-4o");
    assert_eq!(events[0].project.as_deref(), Some("proj-demo"));
    assert_eq!(events[2].model, "o3-mini");
    assert_eq!(events[2].project.as_deref(), Some("proj-sandbox"));
    assert_ne!(events[0].timestamp, events[2].timestamp);
    assert_duplicate_is_skipped(&events, "openai-api");
}

#[test]
fn drifted_usage_bucket_does_not_hide_valid_results() {
    take_skip_counts();
    let page = json!({"data": [
        {"start_time": 1765000000, "results": {"model": "gpt-4o", "input_tokens": 340}},
        {"start_time": 1765003600, "results": [{"model": "o3-mini", "input_tokens": 220}]}
    ]});

    let events = apis::parse_openai_usage_page(&page, Timestamp::UNIX_EPOCH);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].input_tokens, 220);
    assert_eq!(events[0].model, "o3-mini");
}
