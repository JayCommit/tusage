use crate::collectors::common::{open_sqlite_ro, sqlite_table_exists};
use crate::collectors::downloads::{self, CandidateExport};
use crate::paths;
use directories::BaseDirs;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApiProvider {
    OpenAi,
    Anthropic,
    OpenRouter,
    Gemini,
    Xai,
}

impl ApiProvider {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApiProvider::OpenAi => "openai",
            ApiProvider::Anthropic => "anthropic",
            ApiProvider::OpenRouter => "openrouter",
            ApiProvider::Gemini => "gemini",
            ApiProvider::Xai => "xai",
        }
    }
}

#[derive(Clone)]
pub struct DiscoveredCredential {
    pub provider: ApiProvider,
    pub key: Zeroizing<String>,
    pub origin: String,
    pub is_admin_key: bool,
}

impl std::fmt::Debug for DiscoveredCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiscoveredCredential")
            .field("provider", &self.provider)
            .field("origin", &self.origin)
            .field("is_admin_key", &self.is_admin_key)
            .field("key", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ToolAuthStatus {
    pub collector_kind: &'static str,
    pub display_name: String,
    pub signed_in: bool,
    pub auth_origin: Option<String>,
    pub login_hint: String,
}

#[derive(Debug, Clone)]
pub struct DiscoveredSource {
    pub kind: &'static str,
    pub label: String,
    pub path: PathBuf,
}

#[derive(Debug, Default)]
pub struct DiscoveryReport {
    pub local_sources: Vec<DiscoveredSource>,
    pub download_candidates: Vec<CandidateExport>,
    pub credentials: Vec<DiscoveredCredential>,
    pub installed_clis: Vec<String>,
    pub tool_auth: Vec<ToolAuthStatus>,
}

pub fn discover_all(include_downloads: bool) -> DiscoveryReport {
    let mut report = DiscoveryReport::default();

    let push_many = |out: &mut Vec<DiscoveredSource>,
                     kind: &'static str,
                     label: &str,
                     paths_list: Vec<PathBuf>| {
        for p in paths_list {
            out.push(DiscoveredSource {
                kind,
                label: label.to_string(),
                path: p,
            });
        }
    };

    push_many(
        &mut report.local_sources,
        "claude-code",
        "Claude Code",
        paths::claude_code_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "cursor",
        "Cursor IDE",
        paths::cursor_user_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "cursor",
        "Windsurf IDE",
        paths::windsurf_user_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "grok-build",
        "Grok Build CLI",
        paths::grok_build_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "grok-bot",
        "Grok Bot",
        paths::grok_bot_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "gemini-cli",
        "Gemini CLI",
        paths::gemini_cli_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "antigravity",
        "Antigravity",
        paths::antigravity_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "codex-cli",
        "Codex CLI",
        paths::codex_cli_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "opencode",
        "OpenCode",
        paths::opencode_dirs(),
    );
    for (ext_label, p) in paths::cline_roo_dirs() {
        report.local_sources.push(DiscoveredSource {
            kind: "cline-roo",
            label: ext_label,
            path: p,
        });
    }
    push_many(
        &mut report.local_sources,
        "copilot-chat",
        "GitHub Copilot Chat",
        paths::copilot_chat_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "llm-cli",
        "llm CLI",
        paths::llm_cli_db_paths(),
    );
    push_many(
        &mut report.local_sources,
        "continue-dev",
        "Continue.dev",
        paths::continue_dev_dirs(),
    );
    push_many(
        &mut report.local_sources,
        "aider",
        "Aider",
        paths::aider_paths(),
    );
    push_many(
        &mut report.local_sources,
        "lmstudio",
        "LM Studio",
        paths::lmstudio_dirs(),
    );

    report.installed_clis = detect_installed_clis();

    if include_downloads {
        let mut seen = HashSet::new();
        for dl_dir in paths::downloads_dirs() {
            for cand in downloads::find_candidate_exports(&dl_dir) {
                if seen.insert(cand.path.clone()) {
                    report.download_candidates.push(cand);
                }
            }
        }
    }

    report.credentials = discover_credentials(&paths::cli_credential_files());
    report.tool_auth = detect_tool_auth_statuses(&report.installed_clis, &report.local_sources);

    report
}

pub fn detect_tool_auth_statuses(
    installed_clis: &[String],
    local_sources: &[DiscoveredSource],
) -> Vec<ToolAuthStatus> {
    let mut statuses = Vec::new();
    let base = BaseDirs::new();
    let has_cli = |names: &[&str]| installed_clis.iter().any(|c| names.iter().any(|n| c == n));
    let has_src = |kind: &str| local_sources.iter().any(|s| s.kind == kind);

    let claude_installed = has_cli(&["claude"])
        || has_src("claude-code")
        || base
            .as_ref()
            .map(|b| b.home_dir().join(".claude").exists())
            .unwrap_or(false);
    if claude_installed {
        let origin = find_env(&["ANTHROPIC_API_KEY", "ANTHROPIC_ADMIN_KEY"]).or_else(|| {
            let b = base.as_ref()?;
            let h = b.home_dir();
            for p in [
                h.join(".claude").join(".credentials.json"),
                h.join(".claude").join("credentials.json"),
                h.join(".claude").join("auth.json"),
            ] {
                if json_has_auth_token(&p) {
                    return Some(p.display().to_string());
                }
            }
            let claude_json = h.join(".claude.json");
            if json_contains_key(&claude_json, "oauthAccount") {
                return Some(claude_json.display().to_string());
            }
            None
        });
        statuses.push(ToolAuthStatus {
            collector_kind: "claude-code",
            display_name: "Claude Code".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "run 'claude' to sign in if you use it".into(),
        });
    }

    let grok_installed = has_cli(&["grok", "grok-build"])
        || has_src("grok-build")
        || base
            .as_ref()
            .map(|b| {
                b.home_dir().join(".grok").exists()
                    || b.config_dir().join("grok").exists()
                    || b.data_local_dir().join("grok").exists()
            })
            .unwrap_or(false);
    if grok_installed {
        let origin = detect_grok_auth(base.as_ref());
        statuses.push(ToolAuthStatus {
            collector_kind: "grok-build",
            display_name: "Grok Build".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "run 'grok' to sign in if you use it".into(),
        });
    }

    let grokbot_installed = has_cli(&["grokbot"]) || has_src("grok-bot");
    if grokbot_installed {
        let origin = base.as_ref().and_then(|b| {
            let h = b.home_dir();
            for p in [
                h.join(".grokbot").join("auth.json"),
                h.join(".grokbot").join("credentials.json"),
                h.join(".grokbot").join("local-computer-use-gate.json"),
            ] {
                if p.is_file() {
                    return Some(p.display().to_string());
                }
            }
            None
        });
        statuses.push(ToolAuthStatus {
            collector_kind: "grok-bot",
            display_name: "Grok Bot".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "open Grok Bot and sign in if you use it".into(),
        });
    }

    let codex_installed = has_cli(&["codex"]) || has_src("codex-cli");
    if codex_installed {
        let origin = find_env(&["OPENAI_API_KEY", "OPENAI_ADMIN_KEY"]).or_else(|| {
            let mut candidates = Vec::new();
            if let Ok(ch) = std::env::var("CODEX_HOME") {
                candidates.push(PathBuf::from(ch).join("auth.json"));
            }
            if let Some(b) = base.as_ref() {
                candidates.push(b.home_dir().join(".codex").join("auth.json"));
            }
            candidates
                .into_iter()
                .find(|p| json_has_auth_token(p))
                .map(|p| p.display().to_string())
        });
        statuses.push(ToolAuthStatus {
            collector_kind: "codex-cli",
            display_name: "Codex CLI".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "run 'codex' to sign in".into(),
        });
    }

    let cursor_installed = has_cli(&["cursor"]) || has_src("cursor");
    if cursor_installed {
        let origin = detect_cursor_auth();
        statuses.push(ToolAuthStatus {
            collector_kind: "cursor",
            display_name: "Cursor IDE".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "sign in to Cursor IDE (or drop Billing CSV from cursor.com/settings into ~/Downloads)".into(),
        });
    }

    let gemini_installed = has_cli(&["gemini", "antigravity", "agy"])
        || has_src("gemini-cli")
        || has_src("antigravity");
    if gemini_installed {
        let origin = find_env(&["GEMINI_API_KEY", "GOOGLE_API_KEY"]).or_else(|| {
            let b = base.as_ref()?;
            let g = b.home_dir().join(".gemini");
            for p in [
                g.join("oauth_creds.json"),
                g.join("google_accounts.json"),
                g.join("antigravity-cli").join("auth.json"),
            ] {
                if p.is_file() {
                    return Some(p.display().to_string());
                }
            }
            if has_src("antigravity") {
                return Some(g.join("antigravity").display().to_string());
            }
            None
        });
        statuses.push(ToolAuthStatus {
            collector_kind: "gemini-cli",
            display_name: "Gemini / Antigravity".into(),
            signed_in: origin.is_some(),
            auth_origin: origin,
            login_hint: "run 'gemini' to sign in if you use Gemini CLI".into(),
        });
    }

    statuses
}

fn find_env(vars: &[&str]) -> Option<String> {
    for v in vars {
        if let Ok(val) = std::env::var(v) {
            if !val.trim().is_empty() {
                return Some(format!("env:{v}"));
            }
        }
    }
    None
}

pub fn detect_grok_auth(base: Option<&BaseDirs>) -> Option<String> {
    if let Some(e) = find_env(&["XAI_API_KEY", "XAI_MANAGEMENT_KEY", "GROK_API_KEY"]) {
        return Some(e);
    }
    let mut candidates = Vec::new();
    if let Ok(gh) = std::env::var("GROK_HOME") {
        candidates.push(PathBuf::from(&gh).join("auth.json"));
        candidates.push(PathBuf::from(&gh).join("credentials.json"));
    }
    if let Some(b) = base {
        let h = b.home_dir();
        for dir in [
            h.join(".grok"),
            b.config_dir().join("grok"),
            b.data_local_dir().join("grok"),
            b.config_dir().join("grok-build"),
            b.data_local_dir().join("grok-build"),
        ] {
            candidates.push(dir.join("auth.json"));
            candidates.push(dir.join("credentials.json"));
        }
    }
    candidates
        .into_iter()
        .find(|p| json_has_auth_token(p))
        .map(|p| p.display().to_string())
}

fn detect_cursor_auth() -> Option<String> {
    for user_dir in paths::vscode_family_user_dirs("Cursor") {
        let vscdb = user_dir.join("globalStorage").join("state.vscdb");
        if !vscdb.is_file() {
            continue;
        }
        let Ok(conn) = open_sqlite_ro(&vscdb) else {
            continue;
        };
        if !sqlite_table_exists(&conn, "ItemTable") {
            continue;
        }
        let found = conn
            .query_row(
                "SELECT 1 FROM ItemTable WHERE key IN ('cursorAuth/cachedEmail', 'cursorAuth/accessToken') AND LENGTH(TRIM(CAST(value AS TEXT))) > 0 LIMIT 1",
                [],
                |_| Ok(()),
            )
            .is_ok();
        if found {
            return Some(vscdb.display().to_string());
        }
    }
    None
}

pub fn json_has_auth_token(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    value_has_token_field(&val)
}

fn value_has_token_field(v: &Value) -> bool {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                let kl = k.to_lowercase();
                if matches!(
                    kl.as_str(),
                    "access_token"
                        | "accesstoken"
                        | "refresh_token"
                        | "refreshtoken"
                        | "id_token"
                        | "token"
                        | "oauth_token"
                        | "session_token"
                        | "api_key"
                        | "apikey"
                        | "openai_api_key"
                        | "anthropic_api_key"
                        | "xai_api_key"
                        | "key"
                ) {
                    if let Value::String(s) = child {
                        if s.trim().len() >= 8 {
                            return true;
                        }
                    }
                }
                if value_has_token_field(child) {
                    return true;
                }
            }
            false
        }
        Value::Array(arr) => arr.iter().any(value_has_token_field),
        _ => false,
    }
}

fn json_contains_key(path: &Path, target: &str) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    val.get(target).map(|v| !v.is_null()).unwrap_or(false)
}

fn detect_installed_clis() -> Vec<String> {
    let tools = [
        "claude",
        "codex",
        "gemini",
        "antigravity",
        "agy",
        "grok",
        "grok-build",
        "grokbot",
        "opencode",
        "aider",
        "llm",
        "cursor",
        "windsurf",
        "ollama",
        "goose",
    ];
    let Some(path_var) = std::env::var_os("PATH") else {
        return Vec::new();
    };

    let mut found = Vec::new();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();

    for tool in tools {
        let exists = dirs.iter().any(|dir| {
            dir.join(tool).is_file()
                || dir.join(format!("{tool}.exe")).is_file()
                || dir.join(format!("{tool}.cmd")).is_file()
                || dir.join(format!("{tool}.bat")).is_file()
        });
        if exists {
            found.push(tool.to_string());
        }
    }
    found
}

pub fn discover_credentials(config_files: &[(String, PathBuf)]) -> Vec<DiscoveredCredential> {
    let mut creds = Vec::new();

    let env_specs: &[(&str, ApiProvider, bool)] = &[
        ("OPENAI_ADMIN_KEY", ApiProvider::OpenAi, true),
        ("OPENAI_API_KEY", ApiProvider::OpenAi, false),
        ("ANTHROPIC_ADMIN_KEY", ApiProvider::Anthropic, true),
        ("ANTHROPIC_API_KEY", ApiProvider::Anthropic, false),
        ("OPENROUTER_API_KEY", ApiProvider::OpenRouter, true),
        ("OPENROUTER_PROVISIONING_KEY", ApiProvider::OpenRouter, true),
        ("GEMINI_API_KEY", ApiProvider::Gemini, false),
        ("GOOGLE_API_KEY", ApiProvider::Gemini, false),
        ("XAI_MANAGEMENT_KEY", ApiProvider::Xai, true),
        ("XAI_API_KEY", ApiProvider::Xai, false),
    ];

    for (var, provider, default_admin) in env_specs {
        if let Ok(val) = std::env::var(var) {
            let val = Zeroizing::new(val);
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let is_admin = *default_admin || looks_like_admin_key(*provider, trimmed);
                push_unique_cred(
                    &mut creds,
                    DiscoveredCredential {
                        provider: *provider,
                        key: Zeroizing::new(trimmed.to_string()),
                        origin: format!("env:{var}"),
                        is_admin_key: is_admin,
                    },
                );
            }
        }
    }

    for (tool_label, path) in config_files {
        for c in extract_creds_from_file(tool_label, path) {
            push_unique_cred(&mut creds, c);
        }
    }

    creds.sort_by_key(|c| (!c.is_admin_key, c.provider.as_str()));
    creds
}

fn push_unique_cred(creds: &mut Vec<DiscoveredCredential>, cand: DiscoveredCredential) {
    if !creds
        .iter()
        .any(|c| c.provider == cand.provider && c.key == cand.key)
    {
        creds.push(cand);
    }
}

fn looks_like_admin_key(provider: ApiProvider, key: &str) -> bool {
    match provider {
        ApiProvider::OpenAi => key.starts_with("sk-admin-"),
        ApiProvider::Anthropic => key.starts_with("sk-ant-admin"),
        ApiProvider::OpenRouter => true,
        _ => false,
    }
}

pub fn looks_like_secret_value(provider: ApiProvider, val: &str) -> bool {
    let v = val.trim();
    if v.len() < 12 || v.chars().any(char::is_whitespace) {
        return false;
    }

    let lower = v.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.contains("://")
        || v.contains('/')
        || v.contains('\\')
    {
        return false;
    }

    if lower.starts_with("claude-")
        || lower.starts_with("gpt-")
        || lower.starts_with("gemini-")
        || lower.starts_with("grok-")
    {
        return false;
    }

    if !v
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return false;
    }

    let has_known_prefix = match provider {
        ApiProvider::OpenAi => v.starts_with("sk-"),
        ApiProvider::Anthropic => v.starts_with("sk-ant-"),
        ApiProvider::OpenRouter => v.starts_with("sk-or-"),
        ApiProvider::Xai => v.starts_with("xai-"),
        ApiProvider::Gemini => v.starts_with("AIza"),
    };
    if has_known_prefix {
        return true;
    }

    if v.len() < 20 {
        return false;
    }

    let has_alpha = v.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = v.chars().any(|c| c.is_ascii_digit());
    has_alpha && has_digit
}

pub fn extract_creds_from_file(tool_label: &str, path: &Path) -> Vec<DiscoveredCredential> {
    let mut out = Vec::new();
    let Ok(content) = std::fs::read_to_string(path) else {
        return out;
    };
    let origin = format!("{} ({})", tool_label, path.display());
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "json" {
        if let Ok(val) = serde_json::from_str::<Value>(&content) {
            extract_creds_from_json(&val, &origin, &mut out);
        }
    } else {
        let is_yaml = ext == "yml" || ext == "yaml";
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let pair = if is_yaml {
                line.split_once(':').or_else(|| line.split_once('='))
            } else {
                line.split_once('=').or_else(|| line.split_once(':'))
            };
            if let Some((k, v)) = pair {
                let key_name = k.trim().to_lowercase();
                let val = v.trim().trim_matches('"').trim_matches('\'').trim();
                if let Some((provider, admin_hint)) = match_explicit_key_name(&key_name) {
                    if looks_like_secret_value(provider, val) {
                        out.push(DiscoveredCredential {
                            provider,
                            key: Zeroizing::new(val.to_string()),
                            origin: origin.clone(),
                            is_admin_key: admin_hint || looks_like_admin_key(provider, val),
                        });
                    }
                }
            }
        }
    }

    out
}

fn match_explicit_key_name(name: &str) -> Option<(ApiProvider, bool)> {
    match name {
        "openai_admin_key" | "openai-admin-key" => Some((ApiProvider::OpenAi, true)),
        "openai_api_key" | "openai-api-key" => Some((ApiProvider::OpenAi, false)),
        "anthropic_admin_key" | "anthropic-admin-key" => Some((ApiProvider::Anthropic, true)),
        "anthropic_api_key" | "anthropic-api-key" => Some((ApiProvider::Anthropic, false)),
        "openrouter_api_key"
        | "openrouter-api-key"
        | "openrouter_provisioning_key"
        | "openrouter-provisioning-key" => Some((ApiProvider::OpenRouter, true)),
        "gemini_api_key" | "gemini-api-key" | "google_api_key" | "google-api-key" => {
            Some((ApiProvider::Gemini, false))
        }
        "xai_management_key" | "xai-management-key" => Some((ApiProvider::Xai, true)),
        "xai_api_key" | "xai-api-key" | "grok_api_key" | "grok-api-key" => {
            Some((ApiProvider::Xai, false))
        }
        _ => None,
    }
}

fn match_key_name(name: &str) -> Option<(ApiProvider, bool)> {
    if let Some(found) = match_explicit_key_name(name) {
        return Some(found);
    }
    match name {
        "openai" => Some((ApiProvider::OpenAi, false)),
        "anthropic" | "claude" => Some((ApiProvider::Anthropic, false)),
        "openrouter" => Some((ApiProvider::OpenRouter, true)),
        "gemini" => Some((ApiProvider::Gemini, false)),
        "grok" | "xai" => Some((ApiProvider::Xai, false)),
        _ => None,
    }
}

fn extract_creds_from_json(val: &Value, origin: &str, out: &mut Vec<DiscoveredCredential>) {
    let Value::Object(map) = val else {
        return;
    };
    for (k, v) in map {
        let kl = k.to_lowercase();
        match v {
            Value::String(s) => {
                let s = s.trim();
                if let Some((provider, admin_hint)) = match_key_name(&kl) {
                    if looks_like_secret_value(provider, s) {
                        out.push(DiscoveredCredential {
                            provider,
                            key: Zeroizing::new(s.to_string()),
                            origin: origin.to_string(),
                            is_admin_key: admin_hint || looks_like_admin_key(provider, s),
                        });
                    }
                }
            }
            Value::Object(inner) => {
                if let Some((provider, admin_hint)) = match_key_name(&kl) {
                    if let Some(s) = inner
                        .get("key")
                        .or_else(|| inner.get("apiKey"))
                        .and_then(|x| x.as_str())
                    {
                        let s = s.trim();
                        if looks_like_secret_value(provider, s) {
                            out.push(DiscoveredCredential {
                                provider,
                                key: Zeroizing::new(s.to_string()),
                                origin: origin.to_string(),
                                is_admin_key: admin_hint || looks_like_admin_key(provider, s),
                            });
                        }
                    }
                }
                extract_creds_from_json(v, origin, out);
            }
            Value::Array(arr) => {
                for item in arr {
                    if let Some(obj) = item.as_object() {
                        if let (Some(prov), Some(key)) = (
                            obj.get("provider").and_then(|s| s.as_str()),
                            obj.get("apiKey").and_then(|s| s.as_str()),
                        ) {
                            if let Some((provider, admin_hint)) =
                                match_key_name(&prov.to_lowercase())
                            {
                                let key = key.trim();
                                if looks_like_secret_value(provider, key) {
                                    out.push(DiscoveredCredential {
                                        provider,
                                        key: Zeroizing::new(key.to_string()),
                                        origin: origin.to_string(),
                                        is_admin_key: admin_hint
                                            || looks_like_admin_key(provider, key),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
