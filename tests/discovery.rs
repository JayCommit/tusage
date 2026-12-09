mod common;

use common::sample_path;
use tempfile::tempdir;
use tusage::{
    collectors::downloads,
    discovery::{self, ApiProvider},
};

#[test]
fn oauth_config_requires_an_auth_token() {
    let dir = tempdir().unwrap();
    let grok_auth = dir.path().join("grok_oauth.json");
    std::fs::write(&grok_auth, r#"{"access_token":"test-not-a-real-token"}"#).unwrap();
    assert!(discovery::json_has_auth_token(&grok_auth));
    let empty_auth = dir.path().join("empty_auth.json");
    std::fs::write(&empty_auth, r#"{}"#).unwrap();
    assert!(!discovery::json_has_auth_token(&empty_auth));
}

#[test]
fn api_keys_are_found_in_cli_config_files() {
    let dir = tempdir().unwrap();
    let codex_auth = dir.path().join("auth.json");
    std::fs::write(
        &codex_auth,
        r#"{"OPENAI_API_KEY": "sk-proj-test-not-a-real-key"}"#,
    )
    .unwrap();

    let opencode_auth = dir.path().join("opencode_auth.json");
    std::fs::write(
        &opencode_auth,
        r#"{"anthropic": {"type": "api", "key": "sk-ant-admin-test-not-a-real-key"}, "openrouter": {"type": "api", "key": "sk-or-v1-test-not-a-real-key"}}"#,
    )
    .unwrap();

    let files = vec![
        ("codex-cli".to_string(), codex_auth),
        ("opencode".to_string(), opencode_auth),
    ];
    let creds = discovery::discover_credentials(&files);

    assert!(creds
        .iter()
        .any(|c| c.provider == ApiProvider::OpenAi && c.origin.contains("codex-cli")));
    assert!(creds
        .iter()
        .any(|c| c.provider == ApiProvider::OpenRouter && c.origin.contains("opencode")));
    let ant = creds
        .iter()
        .find(|c| c.provider == ApiProvider::Anthropic && c.origin.contains("opencode"))
        .expect("should discover anthropic admin key");
    assert!(ant.is_admin_key);
    let dbg = format!("{ant:?}");
    assert!(!dbg.contains("sk-ant-admin-test"));
    assert!(dbg.contains("<redacted>"));
}

#[test]
fn downloads_scan_picks_up_known_export_names() {
    let dir = tempdir().unwrap();
    let dl = dir.path().join("Downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::copy(
        sample_path("chatgpt_conversations.json"),
        dl.join("chatgpt_conversations.json"),
    )
    .unwrap();
    std::fs::copy(
        sample_path("cursor_usage.csv"),
        dl.join("cursor-usage-export.csv"),
    )
    .unwrap();

    let cands = downloads::find_candidate_exports(&dl);
    assert_eq!(cands.len(), 2);
    assert!(cands
        .iter()
        .any(|candidate| candidate.path.ends_with("chatgpt_conversations.json")));
    assert!(cands
        .iter()
        .any(|candidate| candidate.path.ends_with("cursor-usage-export.csv")));
}

#[test]
fn config_scan_rejects_values_that_are_not_api_keys() {
    let dir = tempdir().unwrap();
    let yaml_cfg = dir.path().join("config.yml");
    std::fs::write(
        &yaml_cfg,
        concat!(
            "openai: https://api.openai.com/v1\n",
            "claude: claude-3-5-sonnet-20241022\n",
            "model: gpt-4o\n",
            "OPENAI_API_KEY: /path/to/key.txt\n",
            "ANTHROPIC_API_KEY: short\n",
        ),
    )
    .unwrap();
    let creds = discovery::discover_credentials(&[("test-yaml".to_string(), yaml_cfg)]);
    assert!(
        !creds.iter().any(|c| c.origin.contains("test-yaml")),
        "URLs, model names, paths, and short strings must not be harvested as API keys"
    );
    assert!(!discovery::looks_like_secret_value(
        ApiProvider::OpenAi,
        "https://api.openai.com/v1"
    ));
    assert!(!discovery::looks_like_secret_value(
        ApiProvider::Anthropic,
        "claude-sonnet-4"
    ));
    assert!(discovery::looks_like_secret_value(
        ApiProvider::OpenAi,
        "sk-proj-test-not-a-real-key"
    ));
}
