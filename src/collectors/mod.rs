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

use jiff::{
    civil::{Date, DateTime},
    tz::Offset,
    Timestamp,
};
use serde_json::Value;

pub fn parse_timestamp_value(v: &Value) -> Option<Timestamp> {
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

pub fn parse_timestamp_str(s: &str) -> Option<Timestamp> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(timestamp) = parse_rfc3339(trimmed) {
        return Some(timestamp);
    }
    if let Ok(datetime) = DateTime::strptime("%Y-%m-%d %H:%M:%S", trimmed) {
        return Offset::UTC.to_timestamp(datetime).ok();
    }
    if let Ok(datetime) = DateTime::strptime("%Y-%m-%dT%H:%M:%S", trimmed) {
        return Offset::UTC.to_timestamp(datetime).ok();
    }
    if let Ok(date) = Date::strptime("%Y-%m-%d", trimmed) {
        return Offset::UTC.to_timestamp(date.at(0, 0, 0, 0)).ok();
    }
    if let Ok(f) = trimmed.parse::<f64>() {
        return parse_unix_timestamp(f);
    }
    None
}

fn parse_rfc3339(s: &str) -> Option<Timestamp> {
    s.parse().ok()
}

pub fn parse_until_timestamp_str(s: &str) -> Option<Timestamp> {
    if let Ok(date) = Date::strptime("%Y-%m-%d", s.trim()) {
        return Offset::UTC
            .to_timestamp(date.at(23, 59, 59, 999_999_999))
            .ok();
    }
    parse_timestamp_str(s)
}

pub fn parse_unix_timestamp(val: f64) -> Option<Timestamp> {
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
    let mut nanos = (secs_f.fract().abs() * 1e9).round() as i32;
    if nanos >= 1_000_000_000 {
        secs += 1;
        nanos -= 1_000_000_000;
    }
    Timestamp::new(secs, nanos).ok()
}
