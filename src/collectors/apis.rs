use crate::collectors::common;
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, format_timestamp, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::{estimate_cost_with_provider, CostEstimate};
use anyhow::{Context, Result};
use jiff::{SignedDuration, Timestamp};
use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::HashSet;

const MAX_PAGES: usize = 100;

fn is_token_delim(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']' | ')' | ';')
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn sanitize_error_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len().min(200));
    let mut rest = body;

    while !rest.is_empty() {
        if starts_with_ignore_ascii_case(rest, "sk-")
            || starts_with_ignore_ascii_case(rest, "xai-")
            || starts_with_ignore_ascii_case(rest, "AIza")
        {
            out.push_str("<redacted>");
            let skip = rest.find(is_token_delim).unwrap_or(rest.len());
            rest = &rest[skip..];
        } else if starts_with_ignore_ascii_case(rest, "x-api-key") {
            out.push_str("<redacted>");
            rest = &rest["x-api-key".len()..];
            let sep_len = rest
                .find(|c: char| !matches!(c, ' ' | '\t' | ':' | '='))
                .unwrap_or(rest.len());
            if sep_len > 0 {
                let after_sep = &rest[sep_len..];
                let tok_len = after_sep.find(is_token_delim).unwrap_or(after_sep.len());
                rest = &after_sep[tok_len..];
            }
        } else if starts_with_ignore_ascii_case(rest, "bearer") {
            out.push_str("<redacted>");
            rest = &rest["bearer".len()..];
            let ws_len = rest
                .find(|c: char| c != ' ' && c != '\t')
                .unwrap_or(rest.len());
            if ws_len > 0 {
                let after_ws = &rest[ws_len..];
                let tok_len = after_ws.find(is_token_delim).unwrap_or(after_ws.len());
                rest = &after_ws[tok_len..];
            }
        } else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
        if out.len() > 4096 {
            break;
        }
    }

    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 200 {
        let truncated: String = collapsed.chars().take(197).collect();
        format!("{}...", truncated)
    } else {
        collapsed
    }
}

pub fn parse_openai_usage_page(json: &Value, fallback_ts: Timestamp) -> Vec<UsageEvent> {
    let mut events = Vec::new();
    if let Some(buckets) = json.get("data").and_then(|d| d.as_array()) {
        for bucket in buckets {
            let start_ts = bucket
                .get("start_time")
                .and_then(parse_timestamp_value)
                .unwrap_or(fallback_ts);

            if let Some(results) = bucket.get("results").and_then(|r| r.as_array()) {
                for res in results {
                    let model = res
                        .get("model")
                        .and_then(|s| s.as_str())
                        .unwrap_or("openai-api")
                        .to_string();
                    let raw_input = res
                        .get("input_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let raw_output = res
                        .get("output_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let cache_read = res
                        .get("input_cached_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);

                    let (input, output) =
                        common::split_inclusive_tokens(raw_input, raw_output, cache_read, 0, 0);

                    if input.saturating_add(output).saturating_add(cache_read) == 0 {
                        continue;
                    }

                    let project_id = res
                        .get("project_id")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string());

                    let id = deterministic_id(&[
                        "openai-api-v2",
                        &format_timestamp(start_ts),
                        &model,
                        project_id.as_deref().unwrap_or(""),
                    ]);
                    let cost = estimate_cost_with_provider(
                        "openai", &model, input, output, cache_read, 0, 0,
                    );

                    events.push(UsageEvent {
                        id,
                        timestamp: start_ts,
                        provider: "openai".to_string(),
                        source: "openai-api".to_string(),
                        source_kind: SourceKind::Api,
                        model,
                        input_tokens: input,
                        output_tokens: output,
                        cache_read_tokens: cache_read,
                        cache_write_tokens: 0,
                        reasoning_tokens: 0,
                        cost_usd: cost.map(|cost| cost.usd),
                        cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                        accuracy: TokenAccuracy::Exact,
                        session_id: None,
                        project: project_id,
                        title: None,
                    });
                }
            }
        }
    }
    events
}

pub fn fetch_openai_usage(
    api_key: &str,
    since: Timestamp,
    until: Timestamp,
) -> Result<Vec<UsageEvent>> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    let mut events = Vec::new();
    let mut page: Option<String> = None;
    let mut seen_pages: HashSet<String> = HashSet::new();

    for _ in 0..MAX_PAGES {
        let mut req = client
            .get("https://api.openai.com/v1/organization/usage/completions")
            .bearer_auth(api_key)
            .query(&[
                (
                    "start_time",
                    since.as_nanosecond().div_euclid(1_000_000_000).to_string(),
                ),
                (
                    "end_time",
                    until.as_nanosecond().div_euclid(1_000_000_000).to_string(),
                ),
                ("bucket_width", "1d".to_string()),
                ("group_by", "model".to_string()),
                ("limit", "31".to_string()),
            ]);

        if let Some(ref p) = page {
            req = req.query(&[("page", p)]);
        }

        let resp = req
            .send()
            .context("Failed to call OpenAI Organization Usage API")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            anyhow::bail!(
                "OpenAI Usage API returned {}: {}",
                status,
                sanitize_error_body(&body)
            );
        }

        let json: Value = resp.json()?;
        events.extend(parse_openai_usage_page(&json, since));

        match json.get("next_page").and_then(|n| n.as_str()) {
            Some(next) if !next.is_empty() && seen_pages.insert(next.to_string()) => {
                page = Some(next.to_string());
            }
            _ => break,
        }
    }

    Ok(events)
}

pub fn parse_anthropic_usage_page(json: &Value, fallback_ts: Timestamp) -> Vec<UsageEvent> {
    let mut events = Vec::new();
    if let Some(buckets) = json.get("data").and_then(|d| d.as_array()) {
        for bucket in buckets {
            let start_ts = bucket
                .get("starting_at")
                .and_then(parse_timestamp_value)
                .unwrap_or(fallback_ts);

            if let Some(results) = bucket.get("results").and_then(|r| r.as_array()) {
                for res in results {
                    let model = res
                        .get("model")
                        .and_then(|s| s.as_str())
                        .unwrap_or("claude-api")
                        .to_string();
                    let input = res
                        .get("uncached_input_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let output = res
                        .get("output_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let cache_read = res
                        .get("cache_read_input_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let cache_write = res
                        .pointer("/cache_creation/ephemeral_5m_input_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0)
                        .saturating_add(
                            res.pointer("/cache_creation/ephemeral_1h_input_tokens")
                                .and_then(|x| x.as_u64())
                                .unwrap_or(0),
                        );

                    if input
                        .saturating_add(output)
                        .saturating_add(cache_read)
                        .saturating_add(cache_write)
                        == 0
                    {
                        continue;
                    }

                    let id =
                        deterministic_id(&["anthropic-api", &format_timestamp(start_ts), &model]);
                    let cost = estimate_cost_with_provider(
                        "claude",
                        &model,
                        input,
                        output,
                        cache_read,
                        cache_write,
                        0,
                    );

                    events.push(UsageEvent {
                        id,
                        timestamp: start_ts,
                        provider: "claude".to_string(),
                        source: "anthropic-api".to_string(),
                        source_kind: SourceKind::Api,
                        model,
                        input_tokens: input,
                        output_tokens: output,
                        cache_read_tokens: cache_read,
                        cache_write_tokens: cache_write,
                        reasoning_tokens: 0,
                        cost_usd: cost.map(|cost| cost.usd),
                        cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                        accuracy: TokenAccuracy::Exact,
                        session_id: None,
                        project: None,
                        title: None,
                    });
                }
            }
        }
    }
    events
}

pub fn fetch_anthropic_usage(
    admin_key: &str,
    since: Timestamp,
    until: Timestamp,
) -> Result<Vec<UsageEvent>> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    let mut key_hdr = reqwest::header::HeaderValue::from_str(admin_key)
        .context("Invalid Anthropic API key header")?;
    key_hdr.set_sensitive(true);

    let mut events = Vec::new();
    let mut page: Option<String> = None;
    let mut seen_pages: HashSet<String> = HashSet::new();

    for _ in 0..MAX_PAGES {
        let mut req = client
            .get("https://api.anthropic.com/v1/organizations/usage_report/messages")
            .header("x-api-key", key_hdr.clone())
            .header("anthropic-version", "2023-06-01")
            .query(&[
                ("starting_at", format_timestamp(since)),
                ("ending_at", format_timestamp(until)),
                ("bucket_width", "1d".to_string()),
                ("group_by[]", "model".to_string()),
            ]);

        if let Some(ref p) = page {
            req = req.query(&[("page", p)]);
        }

        let resp = req
            .send()
            .context("Failed to call Anthropic Admin Usage API")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            anyhow::bail!(
                "Anthropic Usage API returned {}: {}",
                status,
                sanitize_error_body(&body)
            );
        }

        let json: Value = resp.json()?;
        events.extend(parse_anthropic_usage_page(&json, since));

        let has_more = json
            .get("has_more")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        if has_more {
            if let Some(next) = json.get("next_page").and_then(|n| n.as_str()) {
                if !next.is_empty() && seen_pages.insert(next.to_string()) {
                    page = Some(next.to_string());
                    continue;
                }
            }
        }
        break;
    }

    Ok(events)
}

pub fn parse_openrouter_activity(json: &Value) -> Vec<UsageEvent> {
    let mut events = Vec::new();

    if let Some(rows) = json.get("data").and_then(|d| d.as_array()) {
        for row in rows {
            let date_str = row.get("date").and_then(|s| s.as_str()).unwrap_or("");
            let timestamp =
                crate::collectors::parse_timestamp_str(date_str).unwrap_or_else(Timestamp::now);
            let model = row
                .get("model")
                .and_then(|s| s.as_str())
                .unwrap_or("openrouter-unknown")
                .to_string();

            let input = row
                .get("prompt_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let output = row
                .get("completion_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let reasoning = row
                .get("reasoning_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);

            if input.saturating_add(output).saturating_add(reasoning) == 0 {
                continue;
            }

            let provider = common::canonical_provider("", &model, "openrouter");
            let cost = row
                .get("usage")
                .and_then(|x| x.as_f64())
                .map(CostEstimate::reported)
                .or_else(|| {
                    estimate_cost_with_provider(&provider, &model, input, output, 0, 0, reasoning)
                });

            let id = deterministic_id(&["openrouter-api", date_str, &model]);
            events.push(UsageEvent {
                id,
                timestamp,
                provider,
                source: "openrouter-api".to_string(),
                source_kind: SourceKind::Api,
                model,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: reasoning,
                cost_usd: cost.map(|cost| cost.usd),
                cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
                accuracy: TokenAccuracy::Exact,
                session_id: None,
                project: None,
                title: None,
            });
        }
    }

    events
}

pub fn fetch_openrouter_usage(api_key: &str) -> Result<Vec<UsageEvent>> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    let resp = client
        .get("https://openrouter.ai/api/v1/activity")
        .bearer_auth(api_key)
        .send()
        .context("Failed to call OpenRouter Activity API")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().unwrap_or_default();
        anyhow::bail!(
            "OpenRouter Activity API returned {}: {}",
            status,
            sanitize_error_body(&body)
        );
    }

    let json: Value = resp.json()?;
    Ok(parse_openrouter_activity(&json))
}

pub fn default_api_window(days: i64) -> (Timestamp, Timestamp) {
    let until = Timestamp::now();
    let since = until - SignedDuration::from_hours(days.max(1).checked_mul(24).unwrap());
    (since, until)
}
