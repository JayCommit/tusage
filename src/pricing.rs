/// Pricing per 1,000,000 tokens in USD.
#[derive(Debug, Clone, Copy)]
pub struct ModelPricing {
    pub input_per_m: f64,
    pub output_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
}

pub fn lookup_pricing(model: &str) -> Option<ModelPricing> {
    let m = model.trim().to_lowercase();
    if m.is_empty() {
        return None;
    }

    if m.contains("claude") || m.contains("sonnet") || m.contains("opus") || m.contains("haiku") {
        if m.contains("opus") {
            return Some(ModelPricing {
                input_per_m: 15.0,
                output_per_m: 75.0,
                cache_read_per_m: 1.5,
                cache_write_per_m: 18.75,
            });
        }
        if m.contains("haiku") {
            return Some(ModelPricing {
                input_per_m: 0.80,
                output_per_m: 4.0,
                cache_read_per_m: 0.08,
                cache_write_per_m: 1.0,
            });
        }
        return Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
        });
    }

    if (m.contains("gpt-5") || m.contains("gpt5")) && m.contains("nano") {
        return Some(ModelPricing {
            input_per_m: 0.05,
            output_per_m: 0.40,
            cache_read_per_m: 0.005,
            cache_write_per_m: 0.05,
        });
    }
    if (m.contains("gpt-5") || m.contains("gpt5")) && m.contains("mini") {
        return Some(ModelPricing {
            input_per_m: 0.25,
            output_per_m: 2.0,
            cache_read_per_m: 0.025,
            cache_write_per_m: 0.25,
        });
    }
    if m.contains("gpt-5") || m.contains("gpt5") || m.contains("codex") || m.contains("spark") {
        return Some(ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
        });
    }
    if m.contains("gpt-4o-mini") || m.contains("gpt-4.1-mini") || m.contains("gpt-4.1-nano") {
        return Some(ModelPricing {
            input_per_m: 0.15,
            output_per_m: 0.60,
            cache_read_per_m: 0.0375,
            cache_write_per_m: 0.15,
        });
    }
    if m.contains("gpt-4.1") {
        return Some(ModelPricing {
            input_per_m: 2.0,
            output_per_m: 8.0,
            cache_read_per_m: 0.50,
            cache_write_per_m: 2.0,
        });
    }
    if m.contains("gpt-4") || m.contains("gpt4") || m.contains("chatgpt") || m.contains("gpt-") {
        return Some(ModelPricing {
            input_per_m: 2.50,
            output_per_m: 10.0,
            cache_read_per_m: 1.25,
            cache_write_per_m: 2.50,
        });
    }
    if m.contains("o3-mini") || m.contains("o4-mini") || m.contains("o1-mini") {
        return Some(ModelPricing {
            input_per_m: 1.10,
            output_per_m: 4.40,
            cache_read_per_m: 0.275,
            cache_write_per_m: 1.10,
        });
    }
    if m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.starts_with("o5")
        || m.contains("/o1")
        || m.contains("/o3")
        || m.contains("/o4")
        || m.contains("openai")
    {
        return Some(ModelPricing {
            input_per_m: 2.0,
            output_per_m: 8.0,
            cache_read_per_m: 0.50,
            cache_write_per_m: 2.0,
        });
    }

    if m.contains("grok") {
        if m.contains("fast") || m.contains("mini") {
            return Some(ModelPricing {
                input_per_m: 0.20,
                output_per_m: 0.50,
                cache_read_per_m: 0.05,
                cache_write_per_m: 0.20,
            });
        }
        return Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.75,
            cache_write_per_m: 3.0,
        });
    }

    if m.contains("gemini") || m.contains("antigravity") {
        if m.contains("flash-lite") {
            return Some(ModelPricing {
                input_per_m: 0.075,
                output_per_m: 0.30,
                cache_read_per_m: 0.01875,
                cache_write_per_m: 0.075,
            });
        }
        if m.contains("flash") {
            return Some(ModelPricing {
                input_per_m: 0.15,
                output_per_m: 0.60,
                cache_read_per_m: 0.0375,
                cache_write_per_m: 0.15,
            });
        }
        return Some(ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.3125,
            cache_write_per_m: 1.25,
        });
    }

    if m.contains("deepseek") {
        return Some(ModelPricing {
            input_per_m: 0.27,
            output_per_m: 1.10,
            cache_read_per_m: 0.07,
            cache_write_per_m: 0.27,
        });
    }

    if m.contains("cursor") || m.contains("copilot") {
        return Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
        });
    }

    None
}

pub fn provider_fallback_pricing(provider: &str) -> Option<ModelPricing> {
    match provider.trim().to_lowercase().as_str() {
        "openai" => Some(ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
        }),
        "claude" | "anthropic" => Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
        }),
        "grok" | "xai" => Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.75,
            cache_write_per_m: 3.0,
        }),
        "gemini" | "google" => Some(ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.3125,
            cache_write_per_m: 1.25,
        }),
        "cursor" | "copilot" => Some(ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
        }),
        _ => None,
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
) -> Option<f64> {
    let p = lookup_pricing(model)?;
    Some(compute_cost(
        p,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
    ))
}

pub fn estimate_cost_with_provider(
    provider: &str,
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    reasoning_tokens: u64,
) -> Option<f64> {
    if provider.eq_ignore_ascii_case("local") {
        return Some(0.0);
    }
    let p = lookup_pricing(model).or_else(|| provider_fallback_pricing(provider))?;
    Some(compute_cost(
        p,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
    ))
}
