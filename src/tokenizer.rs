use std::sync::OnceLock;
use tiktoken_rs::{cl100k_base, o200k_base, CoreBPE};

static O200K: OnceLock<Option<CoreBPE>> = OnceLock::new();
static CL100K: OnceLock<Option<CoreBPE>> = OnceLock::new();

fn get_o200k() -> Option<&'static CoreBPE> {
    O200K.get_or_init(|| o200k_base().ok()).as_ref()
}

fn get_cl100k() -> Option<&'static CoreBPE> {
    CL100K.get_or_init(|| cl100k_base().ok()).as_ref()
}

pub fn count_tokens(text: &str, model_hint: Option<&str>) -> u64 {
    if text.is_empty() {
        return 0;
    }

    let use_o200k = model_hint
        .map(|m| {
            let m = m.to_lowercase();
            m.contains("gpt-4o")
                || m.contains("gpt-4.1")
                || m.contains("gpt-5")
                || m.contains("gpt-6")
                || m.starts_with("o1")
                || m.starts_with("o3")
                || m.starts_with("o4")
                || m.starts_with("o5")
        })
        .unwrap_or(true);

    let bpe = if use_o200k {
        get_o200k().or_else(get_cl100k)
    } else {
        get_cl100k().or_else(get_o200k)
    };

    if let Some(enc) = bpe {
        enc.encode_with_special_tokens(text).len() as u64
    } else {
        ((text.chars().count() as f64) / 4.0).ceil() as u64
    }
}
