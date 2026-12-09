pub mod csv_json;
pub mod html;
pub mod terminal;

pub fn format_tokens(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_compact(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_usd(cost: f64) -> String {
    if !cost.is_finite() {
        return "$0.00".to_string();
    }
    let cents_f = (cost.abs() * 100.0).round();
    let neg = cost < 0.0 && cents_f >= 1.0;
    if cents_f >= u64::MAX as f64 {
        return format!("{}${:.2}", if neg { "-" } else { "" }, cost.abs());
    }
    let cents = cents_f as u64;
    let whole = cents / 100;
    let frac = cents % 100;
    let prefix = if neg { "-$" } else { "$" };
    format!("{prefix}{}.{frac:02}", format_tokens(whole))
}

fn format_cost(row: &crate::model::AggregateRow) -> String {
    let mut cost = format_usd(row.cost_usd);
    if row.fallback_cost_usd > 0.0 {
        cost.push('*');
    }
    cost
}

fn fallback_note(cost: f64) -> String {
    format!(
        "* includes {} priced at a provider default rate because the model isn't in the price table",
        format_usd(cost)
    )
}
