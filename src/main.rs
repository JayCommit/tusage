use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use tusage::collectors::{
    aider, antigravity, apis, claude_code, cline_roo, codex_cli,
    common::{note_skipped_file, take_skip_counts, SkipCounts},
    continue_dev, copilot_chat, cursor,
    exports::{self, ExportFormat},
    gemini_cli, grok_build, llm_cli, lmstudio, opencode, parse_timestamp_str,
    parse_until_timestamp_str,
};
use tusage::db::{Database, GroupBy};
use tusage::discovery;
use tusage::model::{QueryFilter, UsageEvent};
use tusage::paths;
use tusage::pipeline::{self, CollectOptions};
use tusage::report::{csv_json, html, terminal};

#[derive(Parser)]
#[command(
    name = "tusage",
    version,
    about = "Zero-config, cross-platform AI token usage collector. Auto-discovers CLIs, IDE extensions, chat exports and usage APIs."
)]
struct Cli {
    /// Custom path to SQLite database (defaults to OS app-data directory)
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    /// Show all checked locations and examples of skipped files and lines
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Subcommand (defaults to `collect` when omitted for zero-input operation)
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Zero-input auto-discover & collect from local harnesses and ~/Downloads exports (offline by default; pass --sync-api to also query APIs)
    Collect {
        /// Also sync usage from developer APIs (OpenAI, Anthropic, OpenRouter) using env vars or discovered CLI keys
        #[arg(long)]
        sync_api: bool,

        /// Compatibility no-op flag (collection is offline by default unless --sync-api is passed)
        #[arg(long, hide = true)]
        offline: bool,

        /// Skip scanning ~/Downloads for exported chat archives & CSVs
        #[arg(long)]
        no_downloads: bool,

        /// Clear and re-parse all local tool logs cleanly (preserves manual exports & API history)
        #[arg(long)]
        rescan: bool,

        /// Number of days back for synced developer APIs (used with --sync-api)
        #[arg(long, default_value_t = 90)]
        days: i64,

        /// Also write a self-contained HTML dashboard report to this path
        #[arg(long)]
        html: Option<PathBuf>,
    },

    /// Dry-run system inventory: show every installed AI CLI, IDE log dir, ~/Downloads export, and CLI key file found
    Discover {
        /// Skip scanning ~/Downloads
        #[arg(long)]
        no_downloads: bool,
    },

    /// Scan local AI coding tool logs & harnesses only (offline)
    Scan {
        /// Comma-separated subset to scan (claude-code, cursor, windsurf, grok-build, grok-bot, gemini-cli, antigravity, codex-cli, opencode, cline, copilot-chat, llm-cli, continue-dev, aider, lmstudio)
        #[arg(long)]
        only: Option<String>,

        /// Clear and re-parse all local tool logs cleanly
        #[arg(long)]
        rescan: bool,
    },

    /// Manually import a chat export (.zip/.json), usage CSV, or local log file/directory
    Import {
        /// Path to exported archive, JSON/JSONL/CSV/vscdb/db file, or directory
        path: PathBuf,

        /// Format override: auto, chatgpt, claude-web, grok, grok-build, grok-bot, gemini-takeout, antigravity, cursor-csv, cursor-vscdb, claude-code, gemini-cli, codex-cli, opencode, cline, copilot-chat, llm-cli, continue-dev, aider, lmstudio
        #[arg(long, default_value = "auto")]
        format: String,
    },

    /// Fetch exact usage from Developer APIs (OpenAI, Anthropic, OpenRouter) using env vars or discovered CLI harness keys
    SyncApi {
        /// Provider to sync: openai, anthropic, openrouter, or all
        #[arg(default_value = "all")]
        provider: String,

        /// Number of days back to fetch if --since is not set
        #[arg(long, default_value_t = 90)]
        days: i64,

        /// Start date (YYYY-MM-DD or RFC3339)
        #[arg(long)]
        since: Option<String>,

        /// End date (YYYY-MM-DD or RFC3339)
        #[arg(long)]
        until: Option<String>,
    },

    /// Show terminal summary table of aggregated token usage
    Summary {
        /// Group by: provider, source, model, day, month, year
        #[arg(long, default_value = "provider")]
        by: String,

        #[arg(long)]
        provider: Option<String>,

        #[arg(long)]
        source: Option<String>,

        #[arg(long)]
        model: Option<String>,

        #[arg(long)]
        since: Option<String>,

        #[arg(long)]
        until: Option<String>,
    },

    /// Export usage data to a self-contained HTML dashboard, CSV, or JSON
    Export {
        /// Output format: html, csv, json
        format: String,

        /// Output file path
        #[arg(short, long)]
        out: PathBuf,

        #[arg(long)]
        provider: Option<String>,

        #[arg(long)]
        source: Option<String>,

        #[arg(long)]
        model: Option<String>,

        #[arg(long)]
        since: Option<String>,

        #[arg(long)]
        until: Option<String>,
    },

    /// Print database location and detected local tool directories on this machine
    Paths,

    /// Delete all stored usage events from the local SQLite database
    Reset {
        /// Confirm deleting all stored usage events
        #[arg(long)]
        yes: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let db_path = cli.db.unwrap_or_else(paths::default_db_path);
    let verbose = cli.verbose;

    let command = cli.command.unwrap_or(Commands::Collect {
        sync_api: false,
        offline: false,
        no_downloads: false,
        rescan: false,
        days: 90,
        html: None,
    });

    match command {
        Commands::Collect {
            sync_api,
            offline,
            no_downloads,
            rescan,
            days,
            html,
        } => {
            let mut db = Database::open(&db_path)?;
            let opts = CollectOptions {
                include_downloads: !no_downloads,
                sync_apis: sync_api && !offline,
                api_days: days,
                html_out: html.clone(),
                rescan,
                verbose,
                only: None,
            };
            let outcome = pipeline::run_collect_pipeline(&mut db, &opts)?;
            print!(
                "{}",
                pipeline::render_collect_and_summary(&db, &outcome, verbose)?
            );
            if let Some(p) = html {
                println!("  HTML report written to: {}", p.display());
            }
        }

        Commands::Scan { only, rescan } => {
            if only.is_some() && rescan {
                anyhow::bail!(
                    "--rescan cannot be combined with --only because it clears all local_log rows; run `tusage scan --rescan` without --only"
                );
            }
            let mut db = Database::open(&db_path)?;
            let only_vec = only.map(|s| {
                s.split(',')
                    .map(|p| p.trim().to_lowercase())
                    .filter(|p| !p.is_empty())
                    .collect()
            });
            let opts = CollectOptions {
                include_downloads: false,
                sync_apis: false,
                rescan,
                verbose,
                only: only_vec,
                ..Default::default()
            };
            let outcome = pipeline::run_collect_pipeline(&mut db, &opts)?;
            print!(
                "{}",
                pipeline::render_collect_and_summary(&db, &outcome, verbose)?
            );
        }

        Commands::Discover { no_downloads } => {
            println!("  Database: {}", db_path.display());
            let disc = discovery::discover_all(!no_downloads);
            print!("{}", pipeline::render_discovery_inventory(&disc));
        }

        Commands::Paths => {
            println!("  Database: {}", db_path.display());
            let disc = discovery::discover_all(true);
            print!("{}", pipeline::render_discovery_inventory(&disc));
        }

        Commands::Reset { yes } => {
            if !yes {
                println!("Database: {}", db_path.display());
                println!(
                    "Nothing was deleted. Re-run with `tusage reset --yes` to remove all stored usage events."
                );
                return Ok(());
            }
            let mut db = Database::open(&db_path)?;
            let removed = db.clear_all()?;
            println!(
                "Removed {} usage events from {}",
                removed,
                db_path.display()
            );
        }

        Commands::Import { path, format } => {
            let mut db = Database::open(&db_path)?;
            let fmt = format.to_lowercase();

            take_skip_counts();
            let (result, skips) = if let Err(err) = std::fs::metadata(&path) {
                note_skipped_file(&path, &err);
                (
                    Err(err).with_context(|| format!("Reading {}", path.display())),
                    take_skip_counts(),
                )
            } else if fmt == "auto" {
                auto_import_path(&path)
            } else {
                let result = import_path(&path, &fmt);
                (result, take_skip_counts())
            };
            let skip_summary = pipeline::render_skip_summary([&skips], verbose);
            if result.is_err() {
                eprint!("{skip_summary}");
            }
            let (source_name, events) = result?;

            let st = db.insert_events(&source_name, &events)?;
            println!(
                "Imported {} from {} -> scanned: {}, inserted: {}, duplicates: {}",
                st.source,
                path.display(),
                st.scanned,
                st.inserted,
                st.skipped_duplicates
            );
            print!("{skip_summary}");
        }

        Commands::SyncApi {
            provider,
            days,
            since,
            until,
        } => {
            let p = provider.to_lowercase();
            if !matches!(p.as_str(), "openai" | "anthropic" | "openrouter" | "all") {
                anyhow::bail!(
                    "Unknown API provider '{}'. Expected one of: openai, anthropic, openrouter, all",
                    provider
                );
            }
            let mut db = Database::open(&db_path)?;
            let (def_since, def_until) = apis::default_api_window(days);
            let since_dt = match since {
                Some(ref s) => {
                    parse_timestamp_str(s).with_context(|| format!("Invalid --since date: {s}"))?
                }
                None => def_since,
            };
            let until_dt = match until {
                Some(ref s) => parse_until_timestamp_str(s)
                    .with_context(|| format!("Invalid --until date: {s}"))?,
                None => def_until,
            };

            let creds = discovery::discover_credentials(&paths::cli_credential_files());
            let mut synced_any = false;

            let find_cred =
                |target: discovery::ApiProvider| creds.iter().find(|c| c.provider == target);

            if p == "openai" || p == "all" {
                if let Some(c) = find_cred(discovery::ApiProvider::OpenAi) {
                    let evs = apis::fetch_openai_usage(c.key.as_str(), since_dt, until_dt)?;
                    let st = db.insert_events("openai-api", &evs)?;
                    println!(
                        "OpenAI API ({}): scanned {}, inserted {}, duplicates {}",
                        c.origin, st.scanned, st.inserted, st.skipped_duplicates
                    );
                    synced_any = true;
                } else if p == "openai" {
                    anyhow::bail!(
                        "No OpenAI key found in env or CLI configs (set OPENAI_ADMIN_KEY)."
                    );
                }
            }

            if p == "anthropic" || p == "all" {
                if let Some(c) = find_cred(discovery::ApiProvider::Anthropic) {
                    let evs = apis::fetch_anthropic_usage(c.key.as_str(), since_dt, until_dt)?;
                    let st = db.insert_events("anthropic-api", &evs)?;
                    println!(
                        "Anthropic API ({}): scanned {}, inserted {}, duplicates {}",
                        c.origin, st.scanned, st.inserted, st.skipped_duplicates
                    );
                    synced_any = true;
                } else if p == "anthropic" {
                    anyhow::bail!("No Anthropic Admin key found in env or CLI configs (set ANTHROPIC_ADMIN_KEY).");
                }
            }

            if p == "openrouter" || p == "all" {
                if let Some(c) = find_cred(discovery::ApiProvider::OpenRouter) {
                    let evs = apis::fetch_openrouter_usage(c.key.as_str())?;
                    let st = db.insert_events("openrouter-api", &evs)?;
                    println!(
                        "OpenRouter API ({}): scanned {}, inserted {}, duplicates {}",
                        c.origin, st.scanned, st.inserted, st.skipped_duplicates
                    );
                    synced_any = true;
                } else if p == "openrouter" {
                    anyhow::bail!(
                        "No OpenRouter key found in env or CLI configs (set OPENROUTER_API_KEY)."
                    );
                }
            }

            if !synced_any {
                println!(
                    "No API keys discovered in env vars or installed CLI configs (codex, grok, opencode, llm, aider, continue)."
                );
            }
        }

        Commands::Summary {
            by,
            provider,
            source,
            model,
            since,
            until,
        } => {
            let db = Database::open(&db_path)?;
            let group_by = GroupBy::from_str(&by)?;
            let filter = build_filter(provider, source, model, since, until)?;
            let rows = db.aggregate_by(group_by, &filter)?;
            let totals = db.totals(&filter)?;
            let span = db.date_span(&filter)?;
            print!(
                "{}",
                terminal::render_banner(env!("CARGO_PKG_VERSION"), None)
            );
            if totals.events > 0 {
                print!("\n{}", terminal::render_kpi_strip(&totals, span.as_ref()));
            }
            let title = format!("Usage Summary (by {})", by);
            print!("{}", terminal::render_summary_table(&title, &rows, &totals));
        }

        Commands::Export {
            format,
            out,
            provider,
            source,
            model,
            since,
            until,
        } => {
            let db = Database::open(&db_path)?;
            let filter = build_filter(provider, source, model, since, until)?;

            match format.to_lowercase().as_str() {
                "html" => {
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
                        &out,
                    )?;
                }
                "csv" => {
                    let events = db.query_events(&filter)?;
                    csv_json::export_csv(&events, &out)?;
                }
                "json" => {
                    let events = db.query_events(&filter)?;
                    csv_json::export_json(&events, &out)?;
                }
                other => {
                    anyhow::bail!(
                        "Unsupported export format '{}'. Use html, csv, or json.",
                        other
                    )
                }
            }
            println!("Exported {} report to {}", format, out.display());
        }
    }

    Ok(())
}

type ImportResult = Result<(String, Vec<UsageEvent>)>;

fn import_path(path: &Path, format: &str) -> ImportResult {
    let local = |source: &str, result: Result<Vec<UsageEvent>>| {
        result
            .map(|events| (source.to_string(), events))
            .inspect_err(|err| note_skipped_file(path, err))
    };
    match format {
        "claude-code" => local(format, claude_code::collect_path(path)),
        "cursor-csv" | "cursor-vscdb" | "cursor" => local("cursor", cursor::collect_path(path)),
        "cursor-local" | "cursor-agent" => local(format, cursor::collect_path(path)),
        "grok-build" => local(format, grok_build::collect_grok_build(path)),
        "grok-bot" => local(format, grok_build::collect_grok_bot(path)),
        "gemini-cli" => local(format, gemini_cli::collect_path(path)),
        "antigravity" => local(format, antigravity::collect_path(path)),
        "codex-cli" => local(format, codex_cli::collect_path(path)),
        "opencode" => local(format, opencode::collect_path(path)),
        "cline" | "roo-code" | "kilo-code" => local(format, cline_roo::collect_path(path, format)),
        "copilot-chat" => local(format, copilot_chat::collect_path(path)),
        "llm-cli" => local(format, llm_cli::collect_path(path)),
        "continue-dev" => local(format, continue_dev::collect_path(path)),
        "aider" => local(format, aider::collect_path(path)),
        "lmstudio" => local(format, lmstudio::collect_path(path)),
        "export-auto" => exports::import_export(path, ExportFormat::Auto),
        other => exports::import_export(path, ExportFormat::from_str(other)?),
    }
}

fn auto_import_path(path: &Path) -> (ImportResult, SkipCounts) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let formats: &[&str] = match ext.as_str() {
        "csv" => {
            let result = import_path(path, "cursor-csv")
                .map(|(_, events)| ("cursor-csv".to_string(), events));
            return (result, take_skip_counts());
        }
        "vscdb" => return (import_path(path, "cursor-local"), take_skip_counts()),
        "zip" => return (import_path(path, "export-auto"), take_skip_counts()),
        "md" => return (import_path(path, "aider"), take_skip_counts()),
        "db" | "sqlite" => &["opencode", "llm-cli", "cursor-local"],
        "jsonl" => &[
            "claude-code",
            "grok-build",
            "codex-cli",
            "antigravity",
            "copilot-chat",
            "continue-dev",
            "aider",
            "cursor-agent",
        ],
        _ => &[
            "export-auto",
            "gemini-cli",
            "antigravity",
            "opencode",
            "cline",
            "grok-build",
        ],
    };

    let mut best_skips = SkipCounts::default();
    for &format in formats {
        take_skip_counts();
        let result = import_path(path, format);
        let skips = take_skip_counts();
        if let Ok((_, events)) = &result {
            if !events.is_empty() || format == "export-auto" {
                return (result, skips);
            }
        }
        // Each probe reads the same file, so keep one set of diagnostics.
        if (skips.lines, skips.files) > (best_skips.lines, best_skips.files) {
            best_skips = skips;
        }
    }

    (
        Err(anyhow::anyhow!(
            "Could not auto-detect format for {}. Try specifying --format.",
            path.display()
        )),
        best_skips,
    )
}

fn build_filter(
    provider: Option<String>,
    source: Option<String>,
    model: Option<String>,
    since: Option<String>,
    until: Option<String>,
) -> Result<QueryFilter> {
    let since_dt = match since {
        Some(ref s) => {
            Some(parse_timestamp_str(s).with_context(|| format!("Invalid --since date: {s}"))?)
        }
        None => None,
    };
    let until_dt = match until {
        Some(ref s) => Some(
            parse_until_timestamp_str(s).with_context(|| format!("Invalid --until date: {s}"))?,
        ),
        None => None,
    };
    Ok(QueryFilter {
        provider,
        source,
        model,
        since: since_dt,
        until: until_dt,
    })
}
