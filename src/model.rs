use jiff::{tz::Offset, Timestamp};
use serde::{Deserialize, Serialize, Serializer};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    LocalLog,
    Export,
    Api,
}

impl SourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SourceKind::LocalLog => "local_log",
            SourceKind::Export => "export",
            SourceKind::Api => "api",
        }
    }
}

impl std::str::FromStr for SourceKind {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "local_log" => SourceKind::LocalLog,
            "export" => SourceKind::Export,
            "api" => SourceKind::Api,
            _ => SourceKind::LocalLog,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenAccuracy {
    Exact,
    Estimated,
}

impl TokenAccuracy {
    pub fn as_str(&self) -> &'static str {
        match self {
            TokenAccuracy::Exact => "exact",
            TokenAccuracy::Estimated => "estimated",
        }
    }
}

impl std::str::FromStr for TokenAccuracy {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "exact" => TokenAccuracy::Exact,
            _ => TokenAccuracy::Estimated,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageEvent {
    pub id: String,
    #[serde(serialize_with = "serialize_timestamp")]
    pub timestamp: Timestamp,
    pub provider: String,
    pub source: String,
    pub source_kind: SourceKind,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub cost_usd: Option<f64>,
    #[serde(default)]
    pub cost_is_fallback: bool,
    pub accuracy: TokenAccuracy,
    pub session_id: Option<String>,
    pub project: Option<String>,
    pub title: Option<String>,
}

pub(crate) fn format_timestamp(timestamp: Timestamp) -> String {
    let timestamp_with_offset = timestamp.display_with_offset(Offset::UTC);
    let precision = timestamp_precision(timestamp);
    format!("{timestamp_with_offset:.precision$}")
}

fn serialize_timestamp<S: Serializer>(
    timestamp: &Timestamp,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let precision = timestamp_precision(*timestamp);
    serializer.collect_str(&format_args!("{timestamp:.precision$}"))
}

fn timestamp_precision(timestamp: Timestamp) -> usize {
    let nanos = timestamp.subsec_nanosecond();
    if nanos == 0 {
        0
    } else if nanos % 1_000_000 == 0 {
        3
    } else if nanos % 1_000 == 0 {
        6
    } else {
        9
    }
}

impl UsageEvent {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_read_tokens)
            .saturating_add(self.cache_write_tokens)
            .saturating_add(self.reasoning_tokens)
    }
}

#[derive(Debug, Clone, Default)]
pub struct QueryFilter {
    pub provider: Option<String>,
    pub source: Option<String>,
    pub model: Option<String>,
    pub since: Option<Timestamp>,
    pub until: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AggregateRow {
    pub key: String,
    pub events: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub exact_tokens: u64,
    pub estimated_tokens: u64,
    pub cost_usd: f64,
    pub fallback_cost_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportStats {
    pub source: String,
    pub scanned: usize,
    pub inserted: usize,
    pub skipped_duplicates: usize,
    pub errors: Vec<String>,
}

pub fn deterministic_id(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(b"\x1f");
    }
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}
