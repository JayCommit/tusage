use crate::model::{format_timestamp, UsageEvent};
use anyhow::Result;
use std::borrow::Cow;
use std::path::Path;

/// Prefix formula-triggering cells (`=`, `+`, `-`, `@`, `\t`, `\r`, `\n`) with `'` to prevent CSV injection.
fn sanitize_csv_cell(s: &str) -> Cow<'_, str> {
    if matches!(
        s.as_bytes().first(),
        Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r' | b'\n')
    ) || matches!(
        s.trim_start().as_bytes().first(),
        Some(b'=' | b'+' | b'-' | b'@')
    ) {
        Cow::Owned(format!("'{s}"))
    } else {
        Cow::Borrowed(s)
    }
}

pub fn export_json(events: &[UsageEvent], out_path: &Path) -> Result<()> {
    let json = serde_json::to_string_pretty(events)?;
    std::fs::write(out_path, json)?;
    Ok(())
}

pub fn export_csv(events: &[UsageEvent], out_path: &Path) -> Result<()> {
    let mut wtr = csv::Writer::from_path(out_path)?;
    wtr.write_record([
        "id",
        "timestamp",
        "provider",
        "source",
        "source_kind",
        "model",
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "cache_write_tokens",
        "reasoning_tokens",
        "total_tokens",
        "cost_usd",
        "cost_is_fallback",
        "accuracy",
        "session_id",
        "project",
        "title",
    ])?;

    for ev in events {
        let provider = sanitize_csv_cell(&ev.provider);
        let source = sanitize_csv_cell(&ev.source);
        let model = sanitize_csv_cell(&ev.model);
        let session_id = sanitize_csv_cell(ev.session_id.as_deref().unwrap_or(""));
        let project = sanitize_csv_cell(ev.project.as_deref().unwrap_or(""));
        let title = sanitize_csv_cell(ev.title.as_deref().unwrap_or(""));

        wtr.write_record([
            ev.id.as_str(),
            &format_timestamp(ev.timestamp),
            provider.as_ref(),
            source.as_ref(),
            ev.source_kind.as_str(),
            model.as_ref(),
            &ev.input_tokens.to_string(),
            &ev.output_tokens.to_string(),
            &ev.cache_read_tokens.to_string(),
            &ev.cache_write_tokens.to_string(),
            &ev.reasoning_tokens.to_string(),
            &ev.total_tokens().to_string(),
            &ev.cost_usd.map(|c| format!("{:.6}", c)).unwrap_or_default(),
            &ev.cost_is_fallback.to_string(),
            ev.accuracy.as_str(),
            session_id.as_ref(),
            project.as_ref(),
            title.as_ref(),
        ])?;
    }

    wtr.flush()?;
    Ok(())
}
