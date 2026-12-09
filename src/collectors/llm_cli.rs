use crate::collectors::common::{canonical_provider, open_sqlite_ro, sqlite_table_exists};
use crate::collectors::parse_timestamp_str;
use crate::model::{deterministic_id, SourceKind, TokenAccuracy, UsageEvent};
use crate::pricing::estimate_cost_with_provider;
use crate::tokenizer::count_tokens;
use anyhow::Result;
use jiff::Timestamp;
use std::path::Path;

pub fn collect_path(path: &Path) -> Result<Vec<UsageEvent>> {
    let mut events = Vec::new();
    if !path.is_file() {
        return Ok(events);
    }

    let conn = open_sqlite_ro(path)?;
    if !sqlite_table_exists(&conn, "responses") {
        return Ok(events);
    }

    let mut stmt = conn.prepare(
        "SELECT id, model, prompt, response, conversation_id, datetime_utc, input_tokens, output_tokens FROM responses",
    )?;

    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<i64>>(6)?,
            row.get::<_, Option<i64>>(7)?,
        ))
    })?;

    for r in rows {
        let r = r?;
        let (row_id, model_opt, prompt_opt, resp_opt, conv_id, dt_opt, in_opt, out_opt) = r;
        let model = model_opt.unwrap_or_else(|| "llm-unknown".to_string());
        let timestamp = dt_opt
            .as_deref()
            .and_then(parse_timestamp_str)
            .unwrap_or_else(Timestamp::now);

        let (input, output, accuracy) = match (in_opt, out_opt) {
            (Some(i), Some(o)) if i > 0 || o > 0 => {
                (i.max(0) as u64, o.max(0) as u64, TokenAccuracy::Exact)
            }
            (Some(i), None) if i > 0 => (i.max(0) as u64, 0, TokenAccuracy::Exact),
            (None, Some(o)) if o > 0 => (0, o.max(0) as u64, TokenAccuracy::Exact),
            _ => {
                let p_tok = prompt_opt
                    .as_deref()
                    .map(|s| count_tokens(s, Some(&model)))
                    .unwrap_or(0);
                let r_tok = resp_opt
                    .as_deref()
                    .map(|s| count_tokens(s, Some(&model)))
                    .unwrap_or(0);
                if p_tok + r_tok == 0 {
                    continue;
                }
                (p_tok, r_tok, TokenAccuracy::Estimated)
            }
        };

        let provider = canonical_provider("", &model, "llm-cli");
        let cost = estimate_cost_with_provider(&provider, &model, input, output, 0, 0, 0);
        let id = deterministic_id(&["llm-cli", &row_id]);

        events.push(UsageEvent {
            id,
            timestamp,
            provider,
            source: "llm-cli".to_string(),
            source_kind: SourceKind::LocalLog,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            cost_usd: cost.map(|cost| cost.usd),
            cost_is_fallback: cost.is_some_and(|cost| cost.fallback),
            accuracy,
            session_id: conv_id,
            project: None,
            title: None,
        });
    }

    Ok(events)
}
