use crate::model::AggregateRow;
use crate::report::{fallback_note, format_compact, format_cost, format_tokens};
use anyhow::Result;
use jiff::Timestamp;
use std::path::Path;

/// Escape `<`, `>`, `&`, U+2028, and U+2029 so JSON embedded in `<script>` cannot break out (XSS).
fn json_for_script<T: serde::Serialize + ?Sized>(val: &T) -> Result<String> {
    let raw = serde_json::to_string(val)?;
    Ok(raw
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

pub fn export_html(
    totals: &AggregateRow,
    by_provider: &[AggregateRow],
    by_source: &[AggregateRow],
    by_model: &[AggregateRow],
    by_month: &[AggregateRow],
    out_path: &Path,
) -> Result<()> {
    let provider_json = json_for_script(by_provider)?;
    let source_json = json_for_script(by_source)?;
    let model_json = json_for_script(by_model)?;
    let month_json = json_for_script(by_month)?;
    let generated_at = Timestamp::now().strftime("%Y-%m-%d %H:%M UTC").to_string();

    let exact_pct = if totals.total_tokens > 0 {
        (totals.exact_tokens as f64 / totals.total_tokens as f64) * 100.0
    } else {
        0.0
    };

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>tusage — AI Token Usage Report</title>
<style>
  :root {{
    --bg: #0b0f17;
    --card: #131a26;
    --border: #233044;
    --text: #e6edf3;
    --muted: #8b9bb4;
    --accent: #60a5fa;
    --green: #34d399;
    --amber: #fbbf24;
    --purple: #a78bfa;
    --pink: #f472b6;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, sans-serif;
    background: var(--bg);
    color: var(--text);
    line-height: 1.5;
    padding: 28px 20px 60px;
  }}
  .wrap {{ max-width: 1120px; margin: 0 auto; }}
  header {{
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 12px;
    margin-bottom: 24px;
    border-bottom: 1px solid var(--border);
    padding-bottom: 16px;
  }}
  h1 {{ margin: 0; font-size: 1.65rem; letter-spacing: -0.02em; }}
  .sub {{ color: var(--muted); font-size: 0.9rem; }}
  .kpis {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 14px;
    margin-bottom: 24px;
  }}
  .card {{
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 18px 20px;
  }}
  .kpi-label {{ color: var(--muted); font-size: 0.8rem; text-transform: uppercase; letter-spacing: 0.06em; }}
  .kpi-val {{ font-size: 1.8rem; font-weight: 700; margin-top: 6px; }}
  .kpi-sub {{ color: var(--muted); font-size: 0.82rem; margin-top: 4px; }}
  .grid-2 {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: 16px;
    margin-bottom: 24px;
  }}
  h2 {{ margin: 0 0 14px; font-size: 1.05rem; font-weight: 600; }}
  .bar-row {{ margin-bottom: 12px; }}
  .bar-meta {{ display: flex; justify-content: space-between; font-size: 0.88rem; margin-bottom: 4px; }}
  .bar-track {{ background: #1e293b; height: 10px; border-radius: 999px; overflow: hidden; }}
  .bar-fill {{ height: 100%; border-radius: 999px; transition: width 0.3s ease; }}
  .timeline {{
    display: flex;
    align-items: flex-end;
    gap: 8px;
    height: 180px;
    padding-top: 16px;
    overflow-x: auto;
  }}
  .t-col {{
    flex: 1 0 38px;
    display: flex;
    flex-direction: column;
    align-items: center;
    height: 100%;
    justify-content: flex-end;
  }}
  .t-bar {{
    width: 100%;
    max-width: 42px;
    background: linear-gradient(180deg, var(--accent), var(--purple));
    border-radius: 6px 6px 0 0;
    min-height: 4px;
  }}
  .t-lbl {{ font-size: 0.72rem; color: var(--muted); margin-top: 6px; white-space: nowrap; }}
  .t-val {{ font-size: 0.72rem; color: var(--text); margin-bottom: 4px; }}
  .search {{
    width: 100%;
    max-width: 320px;
    background: #0f1622;
    border: 1px solid var(--border);
    color: var(--text);
    padding: 8px 12px;
    border-radius: 8px;
    margin-bottom: 12px;
    font-size: 0.88rem;
  }}
  table {{ width: 100%; border-collapse: collapse; font-size: 0.88rem; }}
  th, td {{ text-align: left; padding: 10px 8px; border-bottom: 1px solid var(--border); }}
  th {{ color: var(--muted); font-weight: 500; font-size: 0.78rem; text-transform: uppercase; }}
  td.num, th.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
  .badge {{
    display: inline-block;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 0.74rem;
    font-weight: 600;
  }}
  .badge-exact {{ background: rgba(52, 211, 153, 0.15); color: var(--green); }}
  .badge-est {{ background: rgba(251, 191, 36, 0.15); color: var(--amber); }}
  .badge-mix {{ background: rgba(96, 165, 250, 0.15); color: var(--accent); }}
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div>
      <h1>tusage — Lifetime AI Token Usage</h1>
      <div class="sub">Generated {generated_at} &bull; 100% local &amp; offline report</div>
    </div>
  </header>

  <section class="kpis">
    <div class="card">
      <div class="kpi-label">Total Tokens</div>
      <div class="kpi-val">{total_compact}</div>
      <div class="kpi-sub">{total_exact_num} tokens</div>
    </div>
    <div class="card">
      <div class="kpi-label">Estimated API Cost</div>
      <div class="kpi-val">{total_cost}</div>
      <div class="kpi-sub">Across {total_events} events</div>
    </div>
    <div class="card">
      <div class="kpi-label">Exact vs Estimated</div>
      <div class="kpi-val">{exact_pct:.1}% exact</div>
      <div class="kpi-sub">Exact: {exact_compact} &bull; Est: {est_compact}</div>
    </div>
    <div class="card">
      <div class="kpi-label">Input / Output / Cache</div>
      <div class="kpi-val">{in_compact} / {out_compact}</div>
      <div class="kpi-sub">Cache read+write: {cache_compact}</div>
    </div>
  </section>

  <section class="grid-2">
    <div class="card">
      <h2>By Provider</h2>
      <div id="provider-bars"></div>
    </div>
    <div class="card">
      <h2>By Source</h2>
      <div id="source-bars"></div>
    </div>
  </section>

  <section class="card" style="margin-bottom: 24px;">
    <h2>Monthly Token Timeline</h2>
    <div id="timeline" class="timeline"></div>
  </section>

  <section class="card">
    <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:10px;">
      <h2 style="margin:0;">Breakdown by Model</h2>
      <input id="model-filter" class="search" type="text" placeholder="Filter models..." />
    </div>
    <div style="overflow-x:auto;">
      <table>
        <thead>
          <tr>
            <th>Model</th>
            <th class="num">Events</th>
            <th class="num">Input</th>
            <th class="num">Output</th>
            <th class="num">Cache</th>
            <th class="num">Total Tokens</th>
            <th>Accuracy</th>
            <th class="num">Est. Cost</th>
          </tr>
        </thead>
        <tbody id="model-tbody"></tbody>
      </table>
    </div>
    {cost_note}
  </section>
</div>

<script>
const PROVIDERS = {provider_json};
const SOURCES = {source_json};
const MODELS = {model_json};
const MONTHS = {month_json};
const COLORS = ['#60a5fa', '#34d399', '#a78bfa', '#f472b6', '#fbbf24', '#38bdf8', '#fb7185'];

function fmt(n) {{ return Number(n).toLocaleString(); }}
function fmtUsd(n) {{ return '$' + Number(n).toLocaleString(undefined, {{ minimumFractionDigits: 2, maximumFractionDigits: 2 }}); }}
function fmtCost(row) {{ return fmtUsd(row.cost_usd) + (row.fallback_cost_usd > 0 ? '*' : ''); }}
function compact(n) {{
  if (n >= 1e9) return (n/1e9).toFixed(2) + 'B';
  if (n >= 1e6) return (n/1e6).toFixed(2) + 'M';
  if (n >= 1e3) return (n/1e3).toFixed(1) + 'K';
  return String(n);
}}
function esc(s) {{
  return String(s).replace(/[&<>"']/g, c => ({{'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}}[c]));
}}

function renderBars(elId, rows) {{
  const el = document.getElementById(elId);
  if (!rows.length) {{ el.innerHTML = '<div class="sub">No data</div>'; return; }}
  const max = Math.max(...rows.map(r => r.total_tokens), 1);
  el.innerHTML = rows.map((r, i) => `
    <div class="bar-row">
      <div class="bar-meta">
        <span><strong>${{esc(r.key)}}</strong></span>
        <span>${{compact(r.total_tokens)}} &bull; ${{fmtCost(r)}}</span>
      </div>
      <div class="bar-track">
        <div class="bar-fill" style="width:${{Math.max(2, (r.total_tokens/max)*100)}}%; background:${{COLORS[i % COLORS.length]}};"></div>
      </div>
    </div>
  `).join('');
}}

function renderTimeline() {{
  const el = document.getElementById('timeline');
  if (!MONTHS.length) {{ el.innerHTML = '<div class="sub">No monthly data</div>'; return; }}
  const max = Math.max(...MONTHS.map(m => m.total_tokens), 1);
  el.innerHTML = MONTHS.map(m => {{
    const pct = Math.max(4, Math.round((m.total_tokens / max) * 100));
    return `
      <div class="t-col" title="${{esc(m.key)}}: ${{fmt(m.total_tokens)}} tokens (${{fmtCost(m)}})">
        <div class="t-val">${{compact(m.total_tokens)}}</div>
        <div class="t-bar" style="height:${{pct}}%"></div>
        <div class="t-lbl">${{esc(m.key)}}</div>
      </div>
    `;
  }}).join('');
}}

function renderModels(filter) {{
  const q = (filter || '').toLowerCase();
  const rows = MODELS.filter(m => m.key.toLowerCase().includes(q));
  const tbody = document.getElementById('model-tbody');
  tbody.innerHTML = rows.map(r => {{
    const cache = r.cache_read_tokens + r.cache_write_tokens;
    const badge = (r.exact_tokens > 0 && r.estimated_tokens > 0)
      ? '<span class="badge badge-mix">mixed</span>'
      : (r.exact_tokens > 0 ? '<span class="badge badge-exact">exact</span>' : '<span class="badge badge-est">estimated</span>');
    return `
      <tr>
        <td><code>${{esc(r.key)}}</code></td>
        <td class="num">${{fmt(r.events)}}</td>
        <td class="num">${{compact(r.input_tokens)}}</td>
        <td class="num">${{compact(r.output_tokens + r.reasoning_tokens)}}</td>
        <td class="num">${{compact(cache)}}</td>
        <td class="num"><strong>${{fmt(r.total_tokens)}}</strong></td>
        <td>${{badge}}</td>
        <td class="num">${{fmtCost(r)}}</td>
      </tr>
    `;
  }}).join('');
}}

renderBars('provider-bars', PROVIDERS);
renderBars('source-bars', SOURCES);
renderTimeline();
renderModels('');
document.getElementById('model-filter').addEventListener('input', e => renderModels(e.target.value));
</script>
</body>
</html>
"#,
        generated_at = generated_at,
        total_compact = format_compact(totals.total_tokens),
        total_exact_num = format_tokens(totals.total_tokens),
        total_cost = format_cost(totals),
        cost_note = if totals.fallback_cost_usd > 0.0 {
            format!(
                "<p class=\"sub\">{}</p>",
                fallback_note(totals.fallback_cost_usd)
            )
        } else {
            String::new()
        },
        total_events = format_tokens(totals.events),
        exact_pct = exact_pct,
        exact_compact = format_compact(totals.exact_tokens),
        est_compact = format_compact(totals.estimated_tokens),
        in_compact = format_compact(totals.input_tokens),
        out_compact = format_compact(totals.output_tokens + totals.reasoning_tokens),
        cache_compact = format_compact(totals.cache_read_tokens + totals.cache_write_tokens),
        provider_json = provider_json,
        source_json = source_json,
        model_json = model_json,
        month_json = month_json,
    );

    std::fs::write(out_path, html)?;
    Ok(())
}
