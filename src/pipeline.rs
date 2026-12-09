use crate::collectors::{
    aider, antigravity, apis, claude_code, cline_roo, codex_cli,
    common::{note_skipped_file, take_skip_counts, SkipCounts},
    continue_dev, copilot_chat, cursor, downloads, gemini_cli, grok_build, llm_cli, lmstudio,
    opencode,
};
use crate::db::{Database, GroupBy};
use crate::discovery::{
    discover_all, ApiProvider, DiscoveredCredential, DiscoveredSource, DiscoveryReport,
    ToolAuthStatus,
};
use crate::model::{QueryFilter, UsageEvent};
use crate::report::{
    html,
    terminal::{self, header_cell, new_styled_table, render_banner, render_kpi_strip},
};
use anyhow::Result;
use comfy_table::{Attribute, Cell, CellAlignment, Color};
use jiff::Timestamp;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct CollectOptions {
    pub include_downloads: bool,
    pub sync_apis: bool,
    pub api_days: i64,
    pub html_out: Option<PathBuf>,
    pub rescan: bool,
    pub verbose: bool,
    pub only: Option<Vec<String>>,
}

impl Default for CollectOptions {
    fn default() -> Self {
        Self {
            include_downloads: true,
            sync_apis: false,
            api_days: 90,
            html_out: None,
            rescan: false,
            verbose: false,
            only: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CollectorRunRow {
    pub collector: String,
    pub category: &'static str,
    pub status: &'static str,
    pub scanned: usize,
    pub inserted: usize,
    pub notes: String,
    pub skips: SkipCounts,
}

#[derive(Debug, Clone)]
pub struct PipelineOutcome {
    pub rows: Vec<CollectorRunRow>,
    pub parser_refreshed: bool,
    pub installed_clis: Vec<String>,
    pub tool_auth: Vec<ToolAuthStatus>,
    pub api_overlap_providers: Vec<String>,
}

pub fn collect_local_source(src: &DiscoveredSource) -> Result<Vec<UsageEvent>> {
    match src.kind {
        "claude-code" => claude_code::collect_path(&src.path),
        "cursor" => cursor::collect_path(&src.path),
        "grok-build" => grok_build::collect_grok_build(&src.path),
        "grok-bot" => grok_build::collect_grok_bot(&src.path),
        "gemini-cli" => gemini_cli::collect_path(&src.path),
        "antigravity" => antigravity::collect_path(&src.path),
        "codex-cli" => codex_cli::collect_path(&src.path),
        "opencode" => opencode::collect_path(&src.path),
        "cline-roo" => cline_roo::collect_path(&src.path, &src.label),
        "copilot-chat" => copilot_chat::collect_path(&src.path),
        "llm-cli" => llm_cli::collect_path(&src.path),
        "continue-dev" => continue_dev::collect_path(&src.path),
        "aider" => aider::collect_path(&src.path),
        "lmstudio" => lmstudio::collect_path(&src.path),
        _ => Ok(Vec::new()),
    }
}

pub fn run_collect_pipeline(db: &mut Database, opts: &CollectOptions) -> Result<PipelineOutcome> {
    let parser_refreshed = if opts.only.is_none() {
        if opts.rescan {
            db.clear_local_logs()?;
            db.ensure_parser_version()?;
            true
        } else {
            db.ensure_parser_version()?
        }
    } else {
        false
    };

    let disc = discover_all(opts.include_downloads);
    let mut rows = Vec::new();

    let matches_filter = |kind: &str, label: &str| -> bool {
        match &opts.only {
            None => true,
            Some(list) => {
                let k = kind.to_lowercase();
                let l = label.to_lowercase();
                list.iter().any(|x| x == &k || l.contains(x))
            }
        }
    };

    for src in &disc.local_sources {
        if !matches_filter(src.kind, &src.label) {
            continue;
        }
        take_skip_counts();
        let result = collect_local_source(src);
        if let Err(err) = &result {
            note_skipped_file(&src.path, err);
        }
        let skips = take_skip_counts();
        match result {
            Ok(evs) => {
                let st = db.insert_events(&src.label, &evs)?;
                rows.push(CollectorRunRow {
                    collector: src.label.clone(),
                    category: "local",
                    status: if st.scanned > 0 { "ok" } else { "empty" },
                    scanned: st.scanned,
                    inserted: st.inserted,
                    skips,
                    notes: src.path.display().to_string(),
                });
            }
            Err(e) => {
                rows.push(CollectorRunRow {
                    collector: src.label.clone(),
                    category: "local",
                    status: "warn",
                    scanned: 0,
                    inserted: 0,
                    skips,
                    notes: format!("skipped: {e}"),
                });
            }
        }
    }

    if opts.only.is_none() {
        for cand in &disc.download_candidates {
            let fname = cand
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("export")
                .to_string();
            take_skip_counts();
            let result = downloads::collect_candidate(cand);
            let skips = take_skip_counts();
            match result {
                Some((src_name, evs)) => {
                    let st = db.insert_events(&src_name, &evs)?;
                    rows.push(CollectorRunRow {
                        collector: src_name,
                        category: "downloads",
                        status: "ok",
                        scanned: st.scanned,
                        inserted: st.inserted,
                        skips,
                        notes: fname,
                    });
                }
                None => {
                    rows.push(CollectorRunRow {
                        collector: cand.hint.to_string(),
                        category: "downloads",
                        status: "skipped",
                        scanned: 0,
                        inserted: 0,
                        skips,
                        notes: format!("{fname} (not an AI export)"),
                    });
                }
            }
        }
    }

    if opts.sync_apis && opts.only.is_none() {
        let (since, until) = apis::default_api_window(opts.api_days);
        let mut tried_providers = HashSet::new();

        for cred in &disc.credentials {
            if !tried_providers.insert(cred.provider) {
                continue;
            }
            take_skip_counts();
            let result = sync_discovered_credential(db, cred, since, until);
            let skips = take_skip_counts();
            let mut row = result?;
            row.skips = skips;
            rows.push(row);
        }
    }

    if let Some(ref html_path) = opts.html_out {
        let filter = QueryFilter::default();
        let totals = db.totals(&filter)?;
        let by_provider = db.aggregate_by(GroupBy::Provider, &filter)?;
        let by_source = db.aggregate_by(GroupBy::Source, &filter)?;
        let by_model = db.aggregate_by(GroupBy::Model, &filter)?;
        let by_month = db.aggregate_by(GroupBy::Month, &filter)?;
        html::export_html(
            &totals,
            &by_provider,
            &by_source,
            &by_model,
            &by_month,
            html_path,
        )?;
    }

    let api_overlap_providers = if opts.sync_apis {
        detect_api_local_overlap_providers(db)?
    } else {
        Vec::new()
    };

    Ok(PipelineOutcome {
        rows,
        parser_refreshed,
        installed_clis: disc.installed_clis,
        tool_auth: disc.tool_auth,
        api_overlap_providers,
    })
}

fn detect_api_local_overlap_providers(db: &Database) -> Result<Vec<String>> {
    let by_provider = db.aggregate_by(GroupBy::Provider, &QueryFilter::default())?;
    let mut overlapping = Vec::new();
    for prov in &by_provider {
        let sources = db.aggregate_by(
            GroupBy::Source,
            &QueryFilter {
                provider: Some(prov.key.clone()),
                ..Default::default()
            },
        )?;
        let has_api = sources.iter().any(|s| s.key.ends_with("-api"));
        let has_local = sources.iter().any(|s| {
            !s.key.ends_with("-api")
                && !matches!(
                    s.key.as_str(),
                    "chatgpt-export"
                        | "claude-web-export"
                        | "grok-export"
                        | "gemini-takeout"
                        | "cursor-csv"
                )
        });
        if has_api && has_local {
            overlapping.push(prov.key.clone());
        }
    }
    overlapping.sort();
    Ok(overlapping)
}

fn sync_discovered_credential(
    db: &mut Database,
    cred: &DiscoveredCredential,
    since: Timestamp,
    until: Timestamp,
) -> Result<CollectorRunRow> {
    match cred.provider {
        ApiProvider::OpenAi => {
            if !cred.is_admin_key {
                return Ok(CollectorRunRow {
                    collector: "openai-api".into(),
                    skips: SkipCounts::default(),
                    category: "api",
                    status: "needs-admin",
                    scanned: 0,
                    inserted: 0,
                    notes: format!(
                        "standard key in {} (org usage API needs sk-admin-...)",
                        cred.origin
                    ),
                });
            }
            match apis::fetch_openai_usage(cred.key.as_str(), since, until) {
                Ok(evs) => {
                    let st = db.insert_events("openai-api", &evs)?;
                    Ok(CollectorRunRow {
                        collector: "openai-api".into(),
                        skips: SkipCounts::default(),
                        category: "api",
                        status: "ok",
                        scanned: st.scanned,
                        inserted: st.inserted,
                        notes: format!("via {}", cred.origin),
                    })
                }
                Err(e) => Ok(CollectorRunRow {
                    collector: "openai-api".into(),
                    skips: SkipCounts::default(),
                    category: "api",
                    status: "warn",
                    scanned: 0,
                    inserted: 0,
                    notes: format!("{} ({})", cred.origin, truncate(&e.to_string(), 60)),
                }),
            }
        }
        ApiProvider::Anthropic => {
            if !cred.is_admin_key {
                return Ok(CollectorRunRow {
                    collector: "anthropic-api".into(),
                    skips: SkipCounts::default(),
                    category: "api",
                    status: "needs-admin",
                    scanned: 0,
                    inserted: 0,
                    notes: format!(
                        "standard key in {} (org usage API needs sk-ant-admin-...)",
                        cred.origin
                    ),
                });
            }
            match apis::fetch_anthropic_usage(cred.key.as_str(), since, until) {
                Ok(evs) => {
                    let st = db.insert_events("anthropic-api", &evs)?;
                    Ok(CollectorRunRow {
                        collector: "anthropic-api".into(),
                        skips: SkipCounts::default(),
                        category: "api",
                        status: "ok",
                        scanned: st.scanned,
                        inserted: st.inserted,
                        notes: format!("via {}", cred.origin),
                    })
                }
                Err(e) => Ok(CollectorRunRow {
                    collector: "anthropic-api".into(),
                    skips: SkipCounts::default(),
                    category: "api",
                    status: "warn",
                    scanned: 0,
                    inserted: 0,
                    notes: format!("{} ({})", cred.origin, truncate(&e.to_string(), 60)),
                }),
            }
        }
        ApiProvider::OpenRouter => match apis::fetch_openrouter_usage(cred.key.as_str()) {
            Ok(evs) => {
                let st = db.insert_events("openrouter-api", &evs)?;
                Ok(CollectorRunRow {
                    collector: "openrouter-api".into(),
                    skips: SkipCounts::default(),
                    category: "api",
                    status: "ok",
                    scanned: st.scanned,
                    inserted: st.inserted,
                    notes: format!("via {}", cred.origin),
                })
            }
            Err(e) => Ok(CollectorRunRow {
                collector: "openrouter-api".into(),
                skips: SkipCounts::default(),
                category: "api",
                status: "warn",
                scanned: 0,
                inserted: 0,
                notes: format!("{} ({})", cred.origin, truncate(&e.to_string(), 60)),
            }),
        },
        ApiProvider::Gemini | ApiProvider::Xai => Ok(CollectorRunRow {
            collector: format!("{}-api", cred.provider.as_str()),
            skips: SkipCounts::default(),
            category: "api",
            status: "local-only",
            scanned: 0,
            inserted: 0,
            notes: format!("key in {} (using local logs/exports)", cred.origin),
        }),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

pub fn render_skip_summary<'a>(
    counts: impl IntoIterator<Item = &'a SkipCounts>,
    verbose: bool,
) -> String {
    let mut files = 0;
    let mut lines = 0;
    let mut examples = String::new();
    for count in counts {
        files += count.files;
        lines += count.lines;
        if verbose {
            for example in &count.examples {
                examples.push_str(&format!("    {example}\n"));
            }
        }
    }
    if files == 0 && lines == 0 {
        return String::new();
    }

    let mut parts = Vec::new();
    if files > 0 {
        let label = if files == 1 { "file" } else { "files" };
        parts.push(format!("{files} unreadable {label}"));
    }
    if lines > 0 {
        let label = if lines == 1 { "line" } else { "lines" };
        parts.push(format!("{lines} malformed {label}"));
    }
    let hint = if verbose {
        ""
    } else {
        " (run with -v to see which)"
    };
    format!(
        "  Skipped {}{hint}
{examples}",
        parts.join(" and ")
    )
}

pub fn render_pipeline_report(outcome: &PipelineOutcome, verbose: bool) -> String {
    let mut out = String::new();
    let active_rows: Vec<&CollectorRunRow> = outcome
        .rows
        .iter()
        .filter(|r| {
            verbose
                || r.skips.files > 0
                || r.skips.lines > 0
                || (r.status != "empty" && r.status != "skipped")
        })
        .collect();
    let hidden_empty = outcome.rows.len().saturating_sub(active_rows.len());

    out.push_str("\n  Auto-Collect Pipeline\n");

    if active_rows.is_empty() && hidden_empty == 0 {
        out.push_str("  No local AI tools, downloaded exports, or CLI credentials detected.\n");
        out.push_str("  Tip: drop ChatGPT/Claude/Grok/Gemini exports into ~/Downloads or run `tusage import <file>`.\n");
        return out;
    }

    if !active_rows.is_empty() {
        let mut table = new_styled_table();
        table.set_header(vec![
            header_cell("Collector"),
            header_cell("Type"),
            header_cell("Status"),
            header_cell("Scanned"),
            header_cell("New"),
            header_cell("Source / Details"),
        ]);

        for r in &active_rows {
            let status_color = match r.status {
                "ok" => Color::Green,
                "warn" | "needs-admin" => Color::Yellow,
                "local-only" => Color::Cyan,
                _ => Color::DarkGrey,
            };
            table.add_row(vec![
                Cell::new(&r.collector).add_attribute(Attribute::Bold),
                Cell::new(r.category),
                Cell::new(r.status).fg(status_color),
                Cell::new(r.scanned).set_alignment(CellAlignment::Right),
                Cell::new(r.inserted).set_alignment(CellAlignment::Right),
                Cell::new(truncate(&r.notes, 68)),
            ]);
        }
        out.push_str(&table.to_string());
        out.push('\n');
    }

    if hidden_empty > 0 {
        let noun = if hidden_empty == 1 {
            "location"
        } else {
            "locations"
        };
        out.push_str(&format!(
            "  ({hidden_empty} additional empty/skipped {noun} checked — pass -v to list all)\n"
        ));
    }

    out.push_str(&render_skip_summary(
        outcome.rows.iter().map(|row| &row.skips),
        verbose,
    ));

    if !outcome.api_overlap_providers.is_empty() {
        out.push_str(&format!(
            "  Note: org API totals for {} may overlap with local CLI logs (filter with --source in `tusage summary`).\n",
            outcome.api_overlap_providers.join(", ")
        ));
    }

    out
}

pub fn render_discovery_inventory(disc: &DiscoveryReport) -> String {
    let mut out = String::new();
    out.push_str(&render_banner(env!("CARGO_PKG_VERSION"), None));
    out.push_str(&format!(
        "  Detected CLIs on PATH: {}\n\n",
        if disc.installed_clis.is_empty() {
            "(none detected)".to_string()
        } else {
            disc.installed_clis.join(", ")
        }
    ));

    let mut table = new_styled_table();
    table.set_header(vec![
        header_cell("Category"),
        header_cell("Source"),
        header_cell("Details"),
    ]);

    for s in &disc.local_sources {
        table.add_row(vec![
            Cell::new("Local Harness / IDE").fg(Color::Green),
            Cell::new(&s.label).add_attribute(Attribute::Bold),
            Cell::new(s.path.display().to_string()),
        ]);
    }
    for d in &disc.download_candidates {
        table.add_row(vec![
            Cell::new("Downloads Export").fg(Color::Cyan),
            Cell::new(d.hint).add_attribute(Attribute::Bold),
            Cell::new(d.path.display().to_string()),
        ]);
    }
    for c in &disc.credentials {
        let scope = if c.is_admin_key {
            "usage-api ready"
        } else {
            "standard key"
        };
        table.add_row(vec![
            Cell::new("Discovered API Key").fg(Color::Yellow),
            Cell::new(c.provider.as_str()).add_attribute(Attribute::Bold),
            Cell::new(format!("{} [{}]", c.origin, scope)),
        ]);
    }

    for t in &disc.tool_auth {
        let status = if t.signed_in {
            format!(
                "signed in ({})",
                t.auth_origin.as_deref().unwrap_or("detected")
            )
        } else {
            format!("not signed in — {}", t.login_hint)
        };
        table.add_row(vec![
            Cell::new("Tool Auth Status").fg(if t.signed_in {
                Color::Green
            } else {
                Color::Yellow
            }),
            Cell::new(&t.display_name).add_attribute(Attribute::Bold),
            Cell::new(status),
        ]);
    }

    if table.is_empty() {
        out.push_str("  Nothing detected yet on this machine.\n");
    } else {
        out.push_str(&table.to_string());
        out.push('\n');
    }
    out
}

fn render_reminders(
    outcome: &PipelineOutcome,
    collected_sources: &[crate::model::AggregateRow],
) -> String {
    let mut lines = Vec::new();
    let has_data_for = |kind: &str| -> bool {
        collected_sources.iter().any(|s| {
            let k = s.key.to_lowercase();
            match kind {
                "claude-code" => k.contains("claude"),
                "grok-build" => k.contains("grok-build"),
                "grok-bot" => k.contains("grok-bot"),
                "codex-cli" => k.contains("codex"),
                "cursor" => k.contains("cursor"),
                "gemini-cli" => k.contains("gemini") || k.contains("antigravity"),
                _ => k == kind,
            }
        })
    };

    for t in &outcome.tool_auth {
        if has_data_for(t.collector_kind) {
            continue;
        }
        if !t.signed_in {
            lines.push(format!(
                "  ○ {:<20} detected, not signed in (reminder: {})",
                t.display_name, t.login_hint
            ));
        } else {
            let origin = t.auth_origin.as_deref().unwrap_or("local auth");
            let tip = if t.collector_kind == "cursor" {
                "0 local chat records; tip: drop Billing CSV from cursor.com/settings into ~/Downloads"
            } else {
                "0 completed local session logs found yet"
            };
            lines.push(format!(
                "  ● {:<20} signed in ({}) — {}",
                t.display_name,
                truncate(origin, 48),
                tip
            ));
        }
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!("\n  Heads-Up (Detected Tools)\n{}\n", lines.join("\n"))
    }
}

pub fn render_collect_and_summary(
    db: &Database,
    outcome: &PipelineOutcome,
    verbose: bool,
) -> Result<String> {
    let refresh_note = if outcome.parser_refreshed {
        Some("Refreshed local logs with updated parsers")
    } else {
        None
    };

    let mut out = render_banner(env!("CARGO_PKG_VERSION"), refresh_note);
    if !outcome.installed_clis.is_empty() {
        out.push_str(&format!(
            "  CLIs on PATH: {}\n",
            outcome.installed_clis.join(", ")
        ));
    }

    out.push_str(&render_pipeline_report(outcome, verbose));

    let filter = QueryFilter::default();
    let totals = db.totals(&filter)?;
    let span = db.date_span(&filter)?;
    let by_provider = db.aggregate_by(GroupBy::Provider, &filter)?;
    let by_source = db.aggregate_by(GroupBy::Source, &filter)?;

    out.push_str(&render_reminders(outcome, &by_source));

    if totals.events > 0 {
        out.push('\n');
        out.push_str(&render_kpi_strip(&totals, span.as_ref()));
    }

    out.push_str(&terminal::render_summary_table(
        "Usage by Provider",
        &by_provider,
        &totals,
    ));

    if by_source.len() > 1 {
        out.push_str(&terminal::render_summary_table(
            "Usage by Tool / Source",
            &by_source,
            &totals,
        ));
    }

    Ok(out)
}
