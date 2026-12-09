use crate::model::AggregateRow;
use crate::report::{fallback_note, format_compact, format_cost, format_tokens};
use comfy_table::{
    modifiers::UTF8_ROUND_CORNERS, presets::UTF8_FULL, Attribute, Cell, CellAlignment, Color,
    ContentArrangement, Table,
};

pub fn new_styled_table() -> Table {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

pub fn header_cell(text: &str) -> Cell {
    Cell::new(text)
        .add_attribute(Attribute::Bold)
        .fg(Color::Cyan)
}

pub fn render_banner(version: &str, refreshed_note: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "\n  ◆ tusage v{version} — Lifetime AI Token Usage\n"
    ));
    if let Some(note) = refreshed_note {
        out.push_str(&format!("  ↻ {note}\n"));
    }
    out
}

pub fn render_kpi_strip(totals: &AggregateRow, date_span: Option<&(String, String)>) -> String {
    let exact_pct = if totals.total_tokens > 0 {
        (totals.exact_tokens as f64 / totals.total_tokens as f64) * 100.0
    } else {
        0.0
    };
    let exact_label = if totals.estimated_tokens == 0 && totals.exact_tokens > 0 {
        "100% exact".to_string()
    } else if totals.estimated_tokens > 0 && exact_pct >= 99.95 {
        "99.9% exact".to_string()
    } else if totals.exact_tokens == 0 {
        "0% exact".to_string()
    } else {
        format!("{exact_pct:.1}% exact")
    };
    let span_str = match date_span {
        Some((a, b)) if a == b => a.clone(),
        Some((a, b)) => format!("{a} → {b}"),
        None => "—".to_string(),
    };

    let mut table = new_styled_table();
    table.set_header(vec![
        header_cell("Total Tokens"),
        header_cell("Est. API Value"),
        header_cell("Events"),
        header_cell("Accuracy"),
        header_cell("Date Span"),
    ]);
    table.add_row(vec![
        Cell::new(format!(
            "{} ({})",
            format_compact(totals.total_tokens),
            format_tokens(totals.total_tokens)
        ))
        .add_attribute(Attribute::Bold)
        .fg(Color::Green),
        Cell::new(format_cost(totals))
            .add_attribute(Attribute::Bold)
            .fg(Color::Yellow),
        Cell::new(format_tokens(totals.events)),
        Cell::new(format!(
            "{} ({} / {})",
            exact_label,
            format_compact(totals.exact_tokens),
            format_compact(totals.estimated_tokens)
        )),
        Cell::new(span_str).fg(Color::DarkGrey),
    ]);
    format!("{table}\n")
}

pub fn render_summary_table(title: &str, rows: &[AggregateRow], totals: &AggregateRow) -> String {
    let mut out = String::new();
    out.push_str(&format!("\n  {title}\n"));

    if rows.is_empty() {
        out.push_str(
            "  No usage events found yet. Drop exports into ~/Downloads or run `tusage discover`.\n",
        );
        return out;
    }

    let max_tokens = rows
        .iter()
        .map(|r| r.total_tokens)
        .max()
        .unwrap_or(1)
        .max(1);

    let mut table = new_styled_table();
    table.set_header(vec![
        header_cell("Group"),
        header_cell("Events"),
        header_cell("Input"),
        header_cell("Output"),
        header_cell("Cache"),
        header_cell("Total Tokens"),
        header_cell("Accuracy"),
        header_cell("Est. Cost"),
        header_cell("Share"),
    ]);

    let bar_colors = [
        Color::Cyan,
        Color::Green,
        Color::Magenta,
        Color::Yellow,
        Color::Blue,
    ];

    for (idx, r) in rows.iter().enumerate() {
        let cache = r.cache_read_tokens.saturating_add(r.cache_write_tokens);
        let (acc_label, acc_color) = if r.exact_tokens > 0 && r.estimated_tokens > 0 {
            ("mixed", Color::Cyan)
        } else if r.exact_tokens > 0 {
            ("exact", Color::Green)
        } else {
            ("estimated", Color::Yellow)
        };
        let pct = if totals.total_tokens > 0 {
            (r.total_tokens as f64 / totals.total_tokens as f64) * 100.0
        } else {
            0.0
        };
        let filled = ((r.total_tokens as f64 / max_tokens as f64) * 10.0).round() as usize;
        let filled = filled.max(if r.total_tokens > 0 { 1 } else { 0 }).min(10);
        let bar = format!(
            "{}{} {:>5.1}%",
            "█".repeat(filled),
            "░".repeat(10 - filled),
            pct
        );

        table.add_row(vec![
            Cell::new(&r.key).add_attribute(Attribute::Bold),
            Cell::new(format_tokens(r.events)).set_alignment(CellAlignment::Right),
            Cell::new(format_compact(r.input_tokens)).set_alignment(CellAlignment::Right),
            Cell::new(format_compact(
                r.output_tokens.saturating_add(r.reasoning_tokens),
            ))
            .set_alignment(CellAlignment::Right),
            Cell::new(format_compact(cache)).set_alignment(CellAlignment::Right),
            Cell::new(format_tokens(r.total_tokens))
                .add_attribute(Attribute::Bold)
                .set_alignment(CellAlignment::Right),
            Cell::new(acc_label).fg(acc_color),
            Cell::new(format_cost(r))
                .fg(Color::Yellow)
                .set_alignment(CellAlignment::Right),
            Cell::new(bar).fg(bar_colors[idx % bar_colors.len()]),
        ]);
    }

    out.push_str(&table.to_string());
    out.push('\n');
    if rows.iter().any(|row| row.fallback_cost_usd > 0.0) {
        out.push_str(&format!("  {}\n", fallback_note(totals.fallback_cost_usd)));
    }
    out
}
