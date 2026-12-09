use directories::{BaseDirs, ProjectDirs, UserDirs};
use std::path::PathBuf;

pub fn default_db_path() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("dev", "tusage", "tusage") {
        proj.data_dir().join("usage.db")
    } else if let Some(base) = BaseDirs::new() {
        base.home_dir().join(".tusage").join("usage.db")
    } else {
        PathBuf::from("tusage.db")
    }
}

fn dedup_existing(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    dirs.sort();
    dirs.dedup();
    dirs.into_iter().filter(|p| p.exists()).collect()
}

pub fn vscode_family_user_dirs(app_name: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        dirs.push(base.config_dir().join(app_name).join("User"));
        dirs.push(
            base.home_dir()
                .join("Library")
                .join("Application Support")
                .join(app_name)
                .join("User"),
        );
        dirs.push(base.home_dir().join(".config").join(app_name).join("User"));
    }
    dedup_existing(dirs)
}

pub fn all_vscode_family_user_dirs() -> Vec<(String, PathBuf)> {
    let apps = [
        "Code",
        "Code - Insiders",
        "Cursor",
        "Windsurf",
        "VSCodium",
        "Antigravity",
    ];
    let mut out = Vec::new();
    for app in apps {
        for dir in vscode_family_user_dirs(app) {
            out.push((app.to_string(), dir));
        }
    }
    out
}

pub fn claude_code_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        dirs.push(home.join(".claude").join("projects"));
        dirs.push(home.join(".config").join("claude").join("projects"));
    }
    if let Ok(custom) = std::env::var("CLAUDE_CONFIG_DIR") {
        dirs.push(PathBuf::from(custom).join("projects"));
    }
    dedup_existing(dirs)
}

pub fn cursor_user_dirs() -> Vec<PathBuf> {
    let mut dirs = vscode_family_user_dirs("Cursor");
    if let Some(base) = BaseDirs::new() {
        let dot_cursor = base.home_dir().join(".cursor");
        dirs.push(dot_cursor.join("projects"));
        dirs.push(dot_cursor.join("chats"));
    }
    dedup_existing(dirs)
}

pub fn windsurf_user_dirs() -> Vec<PathBuf> {
    vscode_family_user_dirs("Windsurf")
}

pub fn grok_build_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(grok_home) = std::env::var("GROK_HOME") {
        dirs.push(PathBuf::from(grok_home).join("sessions"));
    }
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        dirs.push(home.join(".grok").join("sessions"));
        dirs.push(base.config_dir().join("grok").join("sessions"));
        dirs.push(base.data_local_dir().join("grok").join("sessions"));
        dirs.push(base.config_dir().join("grok-build").join("sessions"));
        dirs.push(base.data_local_dir().join("grok-build").join("sessions"));
    }
    dedup_existing(dirs)
}

pub fn grok_bot_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        dirs.push(home.join(".grokbot"));
        dirs.push(base.config_dir().join("Grok Bot"));
        dirs.push(base.data_local_dir().join("Grok Bot"));
        dirs.push(base.config_dir().join("grokbot"));
        dirs.push(
            home.join("Library")
                .join("Application Support")
                .join("Grok Bot"),
        );
    }
    dedup_existing(dirs)
}

pub fn gemini_cli_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        dirs.push(home.join(".gemini").join("tmp"));
        dirs.push(home.join(".gemini").join("chats"));
        dirs.push(home.join(".gemini").join("sessions"));
        dirs.push(home.join(".gemini").join("history"));
    }
    dedup_existing(dirs)
}

pub fn antigravity_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let g = base.home_dir().join(".gemini");
        dirs.push(g.join("antigravity").join("brain"));
        dirs.push(g.join("antigravity").join("conversations"));
        dirs.push(g.join("antigravity-ide").join("conversations"));
        dirs.push(g.join("antigravity-cli"));
        dirs.push(g.join("jetski").join("brain"));
    }
    dedup_existing(dirs)
}

pub fn codex_cli_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(codex_home) = std::env::var("CODEX_HOME") {
        let ch = PathBuf::from(codex_home);
        dirs.push(ch.join("sessions"));
        dirs.push(ch.join("archived_sessions"));
    }
    if let Some(base) = BaseDirs::new() {
        let cd = base.home_dir().join(".codex");
        dirs.push(cd.join("sessions"));
        dirs.push(cd.join("archived_sessions"));
    }
    dedup_existing(dirs)
}

pub fn opencode_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(xdg_data) = std::env::var("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(xdg_data).join("opencode"));
    }
    if let Some(base) = BaseDirs::new() {
        dirs.push(base.data_local_dir().join("opencode"));
        dirs.push(base.data_dir().join("opencode"));
        dirs.push(
            base.home_dir()
                .join(".local")
                .join("share")
                .join("opencode"),
        );
        dirs.push(base.home_dir().join(".opencode"));
    }
    dedup_existing(dirs)
}

pub fn cline_roo_dirs() -> Vec<(String, PathBuf)> {
    let extensions = [
        ("cline", "saoudrizwan.claude-dev"),
        ("roo-code", "rooveterinaryinc.roo-cline"),
        ("kilo-code", "kilocode.kilo-code"),
    ];
    let mut out = Vec::new();
    for (_ide, user_dir) in all_vscode_family_user_dirs() {
        let gs = user_dir.join("globalStorage");
        for (label, ext_id) in extensions {
            let tasks_dir = gs.join(ext_id).join("tasks");
            if tasks_dir.exists() {
                out.push((label.to_string(), tasks_dir));
            }
        }
    }
    out
}

pub fn copilot_chat_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for (_ide, user_dir) in all_vscode_family_user_dirs() {
        let ws = user_dir.join("workspaceStorage");
        if ws.exists() {
            dirs.push(ws);
        }
        let empty_win = user_dir
            .join("globalStorage")
            .join("emptyWindowChatSessions");
        if empty_win.exists() {
            dirs.push(empty_win);
        }
    }
    dedup_existing(dirs)
}

pub fn llm_cli_db_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(user_dir) = std::env::var("LLM_USER_PATH") {
        paths.push(PathBuf::from(user_dir).join("logs.db"));
    }
    if let Some(base) = BaseDirs::new() {
        paths.push(base.config_dir().join("io.datasette.llm").join("logs.db"));
        paths.push(
            base.home_dir()
                .join("Library")
                .join("Application Support")
                .join("io.datasette.llm")
                .join("logs.db"),
        );
        paths.push(
            base.home_dir()
                .join(".config")
                .join("io.datasette.llm")
                .join("logs.db"),
        );
    }
    dedup_existing(paths)
}

pub fn continue_dev_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let c = base.home_dir().join(".continue");
        dirs.push(c.join("dev_data"));
        dirs.push(c.join("sessions"));
    }
    dedup_existing(dirs)
}

pub fn aider_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        paths.push(home.join(".aider.analytics.jsonl"));
        paths.push(home.join(".aider.chat.history.md"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        paths.push(cwd.join(".aider.chat.history.md"));
    }
    dedup_existing(paths)
}

pub fn lmstudio_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        dirs.push(home.join(".lmstudio").join("conversations"));
        dirs.push(home.join(".cache").join("lm-studio").join("conversations"));
    }
    dedup_existing(dirs)
}

pub fn downloads_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(user) = UserDirs::new() {
        if let Some(dl) = user.download_dir() {
            dirs.push(dl.to_path_buf());
        }
    }
    if let Some(base) = BaseDirs::new() {
        dirs.push(base.home_dir().join("Downloads"));
    }
    dedup_existing(dirs)
}

pub fn cli_credential_files() -> Vec<(String, PathBuf)> {
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(codex_home) = std::env::var("CODEX_HOME") {
        candidates.push((
            "codex-cli".into(),
            PathBuf::from(codex_home).join("auth.json"),
        ));
    }
    if let Ok(grok_home) = std::env::var("GROK_HOME") {
        candidates.push((
            "grok-build".into(),
            PathBuf::from(grok_home).join("auth.json"),
        ));
    }
    if let Ok(llm_dir) = std::env::var("LLM_USER_PATH") {
        candidates.push(("llm-cli".into(), PathBuf::from(llm_dir).join("keys.json")));
    }

    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        candidates.push(("codex-cli".into(), home.join(".codex").join("auth.json")));
        candidates.push(("grok-build".into(), home.join(".grok").join("auth.json")));
        candidates.push((
            "opencode".into(),
            base.data_local_dir().join("opencode").join("auth.json"),
        ));
        candidates.push((
            "opencode".into(),
            home.join(".local")
                .join("share")
                .join("opencode")
                .join("auth.json"),
        ));
        candidates.push((
            "llm-cli".into(),
            base.config_dir().join("io.datasette.llm").join("keys.json"),
        ));
        candidates.push((
            "llm-cli".into(),
            home.join("Library")
                .join("Application Support")
                .join("io.datasette.llm")
                .join("keys.json"),
        ));
        candidates.push((
            "llm-cli".into(),
            home.join(".config")
                .join("io.datasette.llm")
                .join("keys.json"),
        ));
        candidates.push(("aider".into(), home.join(".aider.conf.yml")));
        candidates.push((
            "continue-dev".into(),
            home.join(".continue").join("config.json"),
        ));
    }

    candidates
        .into_iter()
        .filter(|(_, p)| p.is_file())
        .collect()
}
