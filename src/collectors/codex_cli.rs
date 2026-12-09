use crate::collectors::common::{
    canonical_provider, note_skipped_file, read_jsonl_line, split_inclusive_tokens,
    walk_files_by_ext,
};
use crate::collectors::parse_timestamp_value;
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use anyhow::Result;
use jiff::Timestamp;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct TokenTuple {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    reasoning: u64,
}

impl TokenTuple {
    fn from_usage(u: &Value) -> Self {
        Self {
            input: u.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0),
            output: u.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0),
            cache_read: u
                .get("cached_input_tokens")
                .or_else(|| u.pointer("/input_tokens_details/cached_tokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            cache_write: u
                .get("cache_write_input_tokens")
                .or_else(|| u.get("cache_creation_input_tokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            reasoning: u
                .get("reasoning_output_tokens")
                .or_else(|| u.pointer("/output_tokens_details/reasoning_tokens"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        }
    }

    fn is_zero(&self) -> bool {
        self.input == 0
            && self.output == 0
            && self.cache_read == 0
            && self.cache_write == 0
            && self.reasoning == 0
    }

    fn delta_from(&self, prev: Self) -> Self {
        Self {
            input: self.input.saturating_sub(prev.input),
            output: self.output.saturating_sub(prev.output),
            cache_read: self.cache_read.saturating_sub(prev.cache_read),
            cache_write: self.cache_write.saturating_sub(prev.cache_write),
            reasoning: self.reasoning.saturating_sub(prev.reasoning),
        }
    }
}

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    for file in walk_files_by_ext(path, &["jsonl"], 8) {
        if let Err(err) = parse_jsonl_file(&file, &mut events) {
            note_skipped_file(&file, &err);
        }
    }
    Ok(events)
}

pub fn parse_jsonl_file(path: &Path, out: &mut Vec<UsageEvent>) -> Result<()> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut current_model = "gpt-5-codex".to_string();
    let mut model_provider_hint = String::new();
    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let mut project: Option<String> = None;

    // Diff cumulative totals to ignore re-emitted token_count refreshes.
    let mut prev_total: Option<TokenTuple> = None;
    let mut prev_last: Option<TokenTuple> = None;
    let mut turn_seq: usize = 0;

    for (line_idx, line_res) in reader.lines().enumerate() {
        let Some(v) = read_jsonl_line(path, line_idx + 1, line_res)? else {
            continue;
        };

        let ev_type = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
        if ev_type == "session_meta" {
            if let Some(id) = v
                .pointer("/payload/id")
                .and_then(|s| s.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                session_id = Some(id.to_string());
            }
            if let Some(cwd) = v
                .pointer("/payload/cwd")
                .and_then(|s| s.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                project = Some(cwd.to_string());
            }
            if let Some(mp) = v
                .pointer("/payload/model_provider")
                .and_then(|s| s.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                model_provider_hint = mp.to_string();
            }
        }

        if let Some(m) = v
            .pointer("/payload/model")
            .or_else(|| v.pointer("/payload/info/model"))
            .or_else(|| v.pointer("/response/model"))
            .or_else(|| v.get("model"))
            .and_then(|s| s.as_str())
            .map(|s| s.trim())
            .filter(|s| {
                !s.is_empty()
                    && !s.eq_ignore_ascii_case("auto")
                    && !s.eq_ignore_ascii_case("default")
            })
        {
            current_model = m.to_string();
        }

        let delta = if v.pointer("/payload/type").and_then(|s| s.as_str()) == Some("token_count") {
            let total_opt = v
                .pointer("/payload/info/total_token_usage")
                .filter(|u| u.is_object())
                .map(TokenTuple::from_usage);
            let last_opt = v
                .pointer("/payload/info/last_token_usage")
                .filter(|u| u.is_object())
                .map(TokenTuple::from_usage);

            if let Some(total) = total_opt {
                if total.is_zero() {
                    continue;
                }
                let d = match prev_total {
                    Some(prev) => {
                        if total == prev {
                            continue;
                        }
                        if total.input >= prev.input && total.output >= prev.output {
                            total.delta_from(prev)
                        } else {
                            last_opt.unwrap_or(total)
                        }
                    }
                    None => last_opt.unwrap_or(total),
                };
                prev_total = Some(total);
                d
            } else if let Some(last) = last_opt {
                if last.is_zero() || prev_last == Some(last) {
                    continue;
                }
                prev_last = Some(last);
                last
            } else {
                continue;
            }
        } else if let Some(resp_usage) = v.pointer("/response/usage").filter(|u| u.is_object()) {
            let u = TokenTuple::from_usage(resp_usage);
            if u.is_zero() {
                continue;
            }
            u
        } else {
            continue;
        };

        if delta.is_zero() {
            continue;
        }

        let (uncached_input, non_reasoning_output) = split_inclusive_tokens(
            delta.input,
            delta.output,
            delta.cache_read,
            delta.cache_write,
            delta.reasoning,
        );

        let timestamp = v
            .get("timestamp")
            .and_then(parse_timestamp_value)
            .unwrap_or_else(Timestamp::now);

        let provider = if model_provider_hint.eq_ignore_ascii_case("ollama")
            || model_provider_hint.eq_ignore_ascii_case("lmstudio")
            || model_provider_hint.eq_ignore_ascii_case("local")
        {
            "local".to_string()
        } else {
            canonical_provider(&model_provider_hint, &current_model, "openai")
        };

        turn_seq += 1;
        let id = deterministic_id(&[
            "codex-cli-v3",
            session_id.as_deref().unwrap_or(""),
            &turn_seq.to_string(),
            &line_idx.to_string(),
        ]);

        let cost = estimate_cost_with_provider(
            &provider,
            &current_model,
            uncached_input,
            non_reasoning_output,
            delta.cache_read,
            delta.cache_write,
            delta.reasoning,
        );

        out.push(UsageEvent {
            id,
            timestamp,
            provider,
            source: "codex-cli".to_string(),
            source_kind: SourceKind::LocalLog,
            model: current_model.clone(),
            input_tokens: uncached_input,
            output_tokens: non_reasoning_output,
            cache_read_tokens: delta.cache_read,
            cache_write_tokens: delta.cache_write,
            reasoning_tokens: delta.reasoning,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy: TokenAccuracy::Exact,
            session_id: session_id.clone(),
            project: project.clone(),
            title: None,
        });
    }

    Ok(())
}
