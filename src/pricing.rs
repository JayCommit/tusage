/// Pricing per 1,000,000 tokens in USD.
#[derive(Debug, Clone, Copy)]
pub struct ModelPricing {
    pub input_per_m: f64,
    pub output_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
}

/// Standard, short-context API list prices from Anthropic, OpenAI, xAI, Google
/// and DeepSeek pricing pages (or their last published rates). Costs are estimates.
pub const PRICES_CHECKED: &str = "2026-12-09";

pub fn normalize_model(raw: &str) -> String {
    let name = raw.trim().to_lowercase();
    let mut model = name.as_str();
    while let Some((prefix, rest)) = model.split_once('/') {
        if !matches!(
            prefix,
            "anthropic"
                | "openai"
                | "x-ai"
                | "xai"
                | "google"
                | "models"
                | "openrouter"
                | "deepseek"
        ) {
            break;
        }
        model = rest;
    }
    if let Some(rest) = model.strip_prefix("anthropic.").or_else(|| {
        model
            .split_once('.')
            .and_then(|(_, rest)| rest.strip_prefix("anthropic."))
    }) {
        model = rest;
        if let Some((base, revision)) = model.rsplit_once("-v") {
            if let Some((major, minor)) = revision.split_once(':') {
                if digits(major) && digits(minor) {
                    model = base;
                }
            }
        }
    }

    loop {
        let base = model
            .strip_suffix("-latest")
            .or_else(|| {
                strip_date(model, 9, |suffix| {
                    let (separator, date) = suffix.split_at(1);
                    matches!(separator, "-" | "@") && digits(date)
                })
            })
            .or_else(|| {
                strip_date(model, 11, |suffix| {
                    let parts: Vec<_> = suffix.split('-').collect();
                    matches!(parts.as_slice(), ["", year, month, day]
                    if year.len() == 4 && month.len() == 2 && day.len() == 2
                    && digits(year) && digits(month) && digits(day))
                })
            });
        match base {
            Some(base) => model = base,
            None => break,
        }
    }

    if let Some(rest) = model.strip_prefix("claude-") {
        let mut parts: Vec<_> = rest.split('-').collect();
        // Cursor writes claude-4.5-sonnet; Anthropic calls it claude-sonnet-4.5.
        // Claude 3 kept the version first, so only reorder 4 and later.
        if let [version, family, ..] = parts.as_slice() {
            let major = version.split('.').next().unwrap_or("");
            let is_version = version.split('.').all(digits);
            if is_version
                && major.parse::<u32>().is_ok_and(|m| m >= 4)
                && matches!(*family, "opus" | "sonnet" | "haiku")
            {
                parts.swap(0, 1);
                return format!("claude-{}", parts.join("-"));
            }
        }
        let major = usize::from(!digits(parts[0]));
        if let Some([first, second]) = parts.get(major..major + 2) {
            if digits(first) && digits(second) {
                let version = format!("{first}.{second}");
                parts.splice(major..major + 2, [version.as_str()]);
                return format!("claude-{}", parts.join("-"));
            }
        }
    }
    model.to_string()
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn strip_date(model: &str, len: usize, is_date: impl FnOnce(&str) -> bool) -> Option<&str> {
    let index = model.len().checked_sub(len)?;
    let suffix = model.get(index..)?;
    (suffix.is_ascii() && is_date(suffix)).then(|| &model[..index])
}

const fn rates(input: f64, output: f64, cache_read: f64, cache_write: f64) -> ModelPricing {
    ModelPricing {
        input_per_m: input,
        output_per_m: output,
        cache_read_per_m: cache_read,
        cache_write_per_m: cache_write,
    }
}

const MODEL_PRICES: &[(&str, ModelPricing)] = &[
    ("claude-fable-5.2", rates(8.0, 40.0, 0.20, 10.0)),
    ("claude-mythos-5.2", rates(8.0, 40.0, 0.20, 10.0)),
    ("claude-fable-5.1", rates(10.0, 50.0, 0.25, 12.50)),
    ("claude-mythos-5.1", rates(10.0, 50.0, 0.25, 12.50)),
    ("claude-fable-5", rates(10.0, 50.0, 1.0, 12.50)),
    ("claude-mythos-5", rates(10.0, 50.0, 1.0, 12.50)),
    ("claude-opus-5.5", rates(4.0, 20.0, 0.20, 5.0)),
    ("claude-opus-5", rates(5.0, 25.0, 0.50, 6.25)),
    ("claude-opus-4.8", rates(5.0, 25.0, 0.50, 6.25)),
    ("claude-opus-4.7", rates(5.0, 25.0, 0.50, 6.25)),
    ("claude-opus-4.6", rates(5.0, 25.0, 0.50, 6.25)),
    ("claude-opus-4.5", rates(5.0, 25.0, 0.50, 6.25)),
    ("claude-opus-4.1", rates(15.0, 75.0, 1.50, 18.75)),
    ("claude-opus-4", rates(15.0, 75.0, 1.50, 18.75)),
    ("claude-3-opus", rates(15.0, 75.0, 1.50, 18.75)),
    ("claude-sonnet-5.5", rates(2.0, 10.0, 0.10, 2.50)),
    ("claude-sonnet-5", rates(2.0, 10.0, 0.20, 2.50)),
    ("claude-sonnet-4.6", rates(3.0, 15.0, 0.30, 3.75)),
    ("claude-sonnet-4.5", rates(3.0, 15.0, 0.30, 3.75)),
    ("claude-sonnet-4", rates(3.0, 15.0, 0.30, 3.75)),
    ("claude-3.7-sonnet", rates(3.0, 15.0, 0.30, 3.75)),
    ("claude-3.5-sonnet", rates(3.0, 15.0, 0.30, 3.75)),
    ("claude-haiku-5.5", rates(0.10, 0.50, 0.01, 0.125)),
    ("claude-haiku-4.5", rates(1.0, 5.0, 0.10, 1.25)),
    ("claude-3.5-haiku", rates(0.80, 4.0, 0.08, 1.0)),
    ("claude-3-haiku", rates(0.25, 1.25, 0.03, 0.30)),
    ("gpt-6.2-astra", rates(8.0, 40.0, 0.40, 10.0)),
    ("gpt-6.2-sol", rates(2.0, 10.0, 0.10, 2.50)),
    ("gpt-6.1-sol", rates(2.0, 10.0, 0.10, 2.50)),
    ("gpt-6.1-terra", rates(1.0, 5.0, 0.05, 1.25)),
    ("gpt-6-astra", rates(10.0, 50.0, 1.0, 12.50)),
    ("gpt-6-sol", rates(2.0, 10.0, 0.20, 2.50)),
    ("gpt-6-luna", rates(0.10, 0.50, 0.01, 0.125)),
    ("gpt-5.6-sol", rates(5.0, 30.0, 0.50, 6.25)),
    ("gpt-5.6-terra", rates(2.0, 12.0, 0.20, 2.50)),
    ("gpt-5.6-luna", rates(0.20, 1.20, 0.02, 0.25)),
    ("gpt-5.5-pro", rates(30.0, 180.0, 30.0, 30.0)),
    ("gpt-5.4-pro", rates(30.0, 180.0, 30.0, 30.0)),
    ("gpt-5.5", rates(5.0, 30.0, 0.50, 5.0)),
    ("gpt-5.4-mini", rates(0.75, 4.50, 0.075, 0.75)),
    ("gpt-5.4-nano", rates(0.20, 1.25, 0.02, 0.20)),
    ("gpt-5.4", rates(2.50, 15.0, 0.25, 2.50)),
    ("gpt-5.2-pro", rates(21.0, 168.0, 21.0, 21.0)),
    ("gpt-5.2", rates(1.75, 14.0, 0.175, 1.75)),
    ("gpt-5.2-codex", rates(1.75, 14.0, 0.175, 1.75)),
    ("gpt-5.1", rates(1.25, 10.0, 0.125, 1.25)),
    ("gpt-5", rates(1.25, 10.0, 0.125, 1.25)),
    ("gpt-5.1-codex", rates(1.25, 10.0, 0.125, 1.25)),
    ("gpt-5-codex", rates(1.25, 10.0, 0.125, 1.25)),
    ("gpt-5.1-codex-max", rates(1.25, 10.0, 0.125, 1.25)),
    ("gpt-5-pro", rates(15.0, 120.0, 15.0, 15.0)),
    ("gpt-5-mini", rates(0.25, 2.0, 0.025, 0.25)),
    ("gpt-5.1-codex-mini", rates(0.25, 2.0, 0.025, 0.25)),
    ("gpt-5-nano", rates(0.05, 0.40, 0.005, 0.05)),
    ("gpt-4.1", rates(2.0, 8.0, 0.50, 2.0)),
    ("gpt-4.1-mini", rates(0.40, 1.60, 0.10, 0.40)),
    ("gpt-4.1-nano", rates(0.10, 0.40, 0.025, 0.10)),
    ("gpt-4o", rates(2.50, 10.0, 1.25, 2.50)),
    ("gpt-4o-mini", rates(0.15, 0.60, 0.075, 0.15)),
    ("o3-pro", rates(20.0, 80.0, 20.0, 20.0)),
    ("o3", rates(2.0, 8.0, 0.50, 2.0)),
    ("o4-mini", rates(1.10, 4.40, 0.275, 1.10)),
    ("o3-mini", rates(1.10, 4.40, 0.55, 1.10)),
    ("o1-mini", rates(1.10, 4.40, 0.55, 1.10)),
    ("o1", rates(15.0, 60.0, 7.50, 15.0)),
    ("codex-mini", rates(1.50, 6.0, 0.375, 1.50)),
    ("grok-4.7", rates(2.0, 6.0, 0.50, 2.0)),
    ("grok-4.6", rates(2.0, 6.0, 0.50, 2.0)),
    ("grok-4.5", rates(2.0, 6.0, 0.30, 2.0)),
    ("grok-4.3", rates(1.25, 2.50, 0.20, 1.25)),
    ("grok-4.20", rates(1.25, 2.50, 0.20, 1.25)),
    ("grok-4", rates(3.0, 15.0, 0.75, 3.0)),
    ("grok-3", rates(3.0, 15.0, 0.75, 3.0)),
    ("grok-code-fast", rates(0.20, 0.50, 0.05, 0.20)),
    ("grok-4-fast", rates(0.20, 0.50, 0.05, 0.20)),
    ("grok-4.1-fast", rates(0.20, 0.50, 0.05, 0.20)),
    ("grok-3-mini", rates(0.30, 0.50, 0.075, 0.30)),
    ("gemini-4-carbon", rates(4.0, 20.0, 0.20, 4.0)),
    ("gemini-4-argon", rates(4.0, 20.0, 0.20, 4.0)),
    ("gemini-4-neon", rates(3.0, 15.0, 0.15, 3.0)),
    ("gemini-4-hydrogen", rates(1.50, 7.50, 0.075, 1.50)),
    // Gemini 3.8/3.6 Flash promo rates double on 2027-01-01.
    ("gemini-3.8-flash", rates(0.75, 3.75, 0.075, 0.75)),
    ("gemini-3.6-flash", rates(0.75, 3.75, 0.075, 0.75)),
    ("gemini-3.5-flash-lite", rates(0.30, 2.50, 0.03, 0.30)),
    ("gemini-3.1-flash-lite", rates(0.25, 1.50, 0.025, 0.25)),
    ("gemini-3.1-pro", rates(2.0, 12.0, 0.20, 2.0)),
    ("gemini-3-pro", rates(2.0, 12.0, 0.20, 2.0)),
    ("gemini-3-flash", rates(0.50, 3.0, 0.05, 0.50)),
    ("gemini-2.5-pro", rates(1.25, 10.0, 0.125, 1.25)),
    ("gemini-2.5-flash-lite", rates(0.10, 0.40, 0.01, 0.10)),
    ("gemini-2.5-flash", rates(0.30, 2.50, 0.03, 0.30)),
    ("gemini-2.0-flash", rates(0.10, 0.40, 0.025, 0.10)),
    // DeepSeek peak rates. Off-peak rates are half.
    ("deepseek-flash", rates(0.30, 1.20, 0.006, 0.30)),
    ("deepseek-v4-flash", rates(0.30, 1.20, 0.006, 0.30)),
    ("deepseek-v4-pro", rates(1.32, 3.96, 0.044, 1.32)),
    ("deepseek-chat", rates(0.27, 1.10, 0.07, 0.27)),
    ("deepseek-reasoner", rates(0.27, 1.10, 0.07, 0.27)),
    ("deepseek-v3", rates(0.27, 1.10, 0.07, 0.27)),
];

/// Finds the table entry that matches the most of the normalized name, so
/// gpt-5.4-mini beats gpt-5.4 and grok-code-fast-1 still finds grok-code-fast.
/// A prefix only counts when it ends at a hyphen.
pub fn lookup_pricing(model: &str) -> Option<ModelPricing> {
    let model = normalize_model(model);
    MODEL_PRICES
        .iter()
        .filter(|(name, _)| {
            model == *name
                || model
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with('-'))
        })
        .max_by_key(|(name, _)| name.len())
        .map(|&(_, price)| price)
}

pub fn provider_fallback_pricing(provider: &str) -> Option<ModelPricing> {
    let model = match provider.trim().to_lowercase().as_str() {
        "openai" => "gpt-5",
        "claude" | "anthropic" | "cursor" | "copilot" => "claude-sonnet-4.6",
        "grok" | "xai" | "x-ai" => "grok-4.7",
        "gemini" | "google" => "gemini-3.1-pro",
        _ => return None,
    };
    lookup_pricing(model)
}

#[derive(Debug, Clone, Copy)]
pub struct CostEstimate {
    pub usd: f64,
    pub fallback: bool,
}

impl CostEstimate {
    pub fn reported(usd: f64) -> Self {
        Self {
            usd,
            fallback: false,
        }
    }
}

fn compute_cost(
    p: ModelPricing,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    reasoning_tokens: u64,
) -> f64 {
    let cost = (input_tokens as f64 / 1_000_000.0) * p.input_per_m
        + (output_tokens.saturating_add(reasoning_tokens) as f64 / 1_000_000.0) * p.output_per_m
        + (cache_read_tokens as f64 / 1_000_000.0) * p.cache_read_per_m
        + (cache_write_tokens as f64 / 1_000_000.0) * p.cache_write_per_m;
    (cost * 1_000_000.0).round() / 1_000_000.0
}

pub fn estimate_cost_usd(
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    reasoning_tokens: u64,
) -> Option<CostEstimate> {
    estimate_cost_with_provider(
        "",
        model,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
    )
}

pub fn estimate_cost_with_provider(
    provider: &str,
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    reasoning_tokens: u64,
) -> Option<CostEstimate> {
    if provider.eq_ignore_ascii_case("local") {
        return Some(CostEstimate::reported(0.0));
    }
    let (price, fallback) = match lookup_pricing(model) {
        Some(price) => (price, false),
        None => (provider_fallback_pricing(provider)?, true),
    };
    Some(CostEstimate {
        usd: compute_cost(
            price,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            reasoning_tokens,
        ),
        fallback,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_mix_uses_input_output_and_cache_rates() {
        let price = lookup_pricing("claude-sonnet-4").unwrap();
        assert_eq!(
            compute_cost(price, 100_000, 20_000, 200_000, 40_000, 0),
            0.81
        );

        let estimate = estimate_cost_with_provider(
            "claude",
            "claude-sonnet-4",
            100_000,
            20_000,
            200_000,
            40_000,
            0,
        )
        .unwrap();
        assert_eq!(estimate.usd, 0.81);
        assert!(!estimate.fallback);
    }

    #[test]
    fn local_usage_is_free_even_for_a_priced_model() {
        let estimate =
            estimate_cost_with_provider("local", "gpt-4o", 1000, 200, 300, 400, 100).unwrap();
        assert_eq!(estimate.usd, 0.0);
        assert!(!estimate.fallback);
    }

    #[test]
    fn reasoning_tokens_are_billed_at_the_output_rate() {
        let estimate =
            estimate_cost_with_provider("claude", "claude-sonnet-4", 0, 1000, 0, 0, 2000).unwrap();
        assert_eq!(estimate.usd, 0.045);
    }

    #[test]
    fn normalizes_model_aliases_and_preserves_mid_name_ids() {
        for (raw, expected) in [
            (
                " OpenRouter/Anthropic/Claude-3-7-Sonnet-20250219 ",
                "claude-3.7-sonnet",
            ),
            (
                "us.anthropic.claude-sonnet-4-5-20250929-v1:0",
                "claude-sonnet-4.5",
            ),
            ("claude-3-7-sonnet@20250219", "claude-3.7-sonnet"),
            ("claude-opus-4-1", "claude-opus-4.1"),
            ("openai/gpt-5-2025-08-07", "gpt-5"),
            ("x-ai/grok-4.20-0309-reasoning", "grok-4.20-0309-reasoning"),
            ("xai/grok-4.7", "grok-4.7"),
            (
                "google/models/gemini-2.5-flash-lite-latest",
                "gemini-2.5-flash-lite",
            ),
        ] {
            assert_eq!(normalize_model(raw), expected);
            assert_eq!(normalize_model(expected), expected);
        }
    }

    #[test]
    fn cursor_style_claude_names_match_anthropic_names() {
        assert_eq!(normalize_model("claude-4.5-sonnet"), "claude-sonnet-4.5");
        assert_eq!(
            normalize_model("claude-4-opus-thinking"),
            "claude-opus-4-thinking"
        );
        assert_eq!(normalize_model("claude-3.7-sonnet"), "claude-3.7-sonnet");
    }

    #[test]
    fn suffixed_names_fall_back_to_the_base_model_price() {
        assert_eq!(input_output_rates("grok-code-fast-1"), (0.20, 0.50));
        assert_eq!(input_output_rates("gpt-5.1-codex-high"), (1.25, 10.0));
        assert_eq!(input_output_rates("grok-4.20-0309-reasoning"), (1.25, 2.50));
        assert_eq!(
            input_output_rates("claude-sonnet-4-5-thinking"),
            (3.0, 15.0)
        );
        assert_eq!(
            input_output_rates("gemini-2.5-flash-lite-preview"),
            (0.10, 0.40)
        );
        assert!(lookup_pricing("gpt-50").is_none());
    }

    fn input_output_rates(model: &str) -> (f64, f64) {
        let price = lookup_pricing(model).unwrap();
        (price.input_per_m, price.output_per_m)
    }

    #[test]
    fn opus_4_5_uses_new_lower_price() {
        assert_eq!(input_output_rates("claude-opus-4-5"), (5.0, 25.0));
        assert_eq!(input_output_rates("claude-opus-4-1"), (15.0, 75.0));
        assert_eq!(input_output_rates("claude-3-opus"), (15.0, 75.0));
    }

    #[test]
    fn haiku_prices_follow_the_model_version() {
        assert_eq!(input_output_rates("claude-haiku-4-5"), (1.0, 5.0));
        assert_eq!(input_output_rates("claude-3-5-haiku"), (0.80, 4.0));
    }

    #[test]
    fn mini_and_lite_variants_have_their_own_prices() {
        assert_eq!(input_output_rates("gpt-5.4-mini"), (0.75, 4.50));
        assert_eq!(input_output_rates("gpt-5.4"), (2.50, 15.0));
        assert_eq!(input_output_rates("gemini-2.5-flash-lite"), (0.10, 0.40));
        assert_eq!(input_output_rates("gemini-2.5-flash"), (0.30, 2.50));
    }

    #[test]
    fn unknown_model_flags_provider_fallback() {
        let cost =
            estimate_cost_with_provider("claude", "claude-opus", 1_000_000, 0, 0, 0, 0).unwrap();
        assert!(cost.fallback);
        assert_eq!(cost.usd, 3.0);
        assert!(
            !estimate_cost_usd("claude-opus-4.5", 1, 0, 0, 0, 0)
                .unwrap()
                .fallback
        );
    }
}
