pub mod aider;
pub mod antigravity;
pub mod apis;
pub mod claude_code;
pub mod cline_roo;
pub mod codex_cli;
pub mod common;
pub mod continue_dev;
pub mod copilot_chat;
pub mod cursor;
pub mod downloads;
pub mod exports;
pub mod gemini_cli;
pub mod grok_build;
pub mod llm_cli;
pub mod lmstudio;
pub mod opencode;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

pub fn parse_timestamp_value(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::String(s) => parse_timestamp_str(s),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                parse_unix_timestamp(f)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn parse_timestamp_str(s: &str) -> Option<DateTime<Utc>> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Some(Utc.from_utc_datetime(&naive));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Some(Utc.from_utc_datetime(&naive));
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let naive = date.and_hms_opt(0, 0, 0)?;
        return Some(Utc.from_utc_datetime(&naive));
    }
    if let Ok(f) = trimmed.parse::<f64>() {
        return parse_unix_timestamp(f);
    }
    None
}

pub fn parse_until_timestamp_str(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(date) = chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d") {
        return date
            .and_hms_nano_opt(23, 59, 59, 999_999_999)
            .map(|ndt| ndt.and_utc());
    }
    parse_timestamp_str(s)
}

pub fn parse_unix_timestamp(val: f64) -> Option<DateTime<Utc>> {
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    let secs_f = if val > 1e17 {
        val / 1e9
    } else if val > 1e14 {
        val / 1e6
    } else if val > 1e11 {
        val / 1e3
    } else {
        val
    };
    let mut secs = secs_f.trunc() as i64;
    let mut nanos = (secs_f.fract().abs() * 1e9).round() as u32;
    if nanos >= 1_000_000_000 {
        secs += 1;
        nanos -= 1_000_000_000;
    }
    Utc.timestamp_opt(secs, nanos).single()
}
