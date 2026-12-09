# tusage

One command that finds every AI coding tool, IDE extension and chat export on your machine and adds up your lifetime token usage. It's a single Rust binary for Windows, macOS and Linux. It runs offline by default and keeps everything in one local SQLite database.

```bash
tusage            # discover, collect, print a lifetime summary
tusage discover   # read-only inventory of what it found, nothing is stored
```

Think of [ccusage](https://github.com/ryoppippi/ccusage), but for every tool at once, not just Claude Code.

![tusage summary output, generated from made-up data](docs/screenshot.png)

## Install

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/JayCommit/tusage/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/JayCommit/tusage/main/install.ps1 | iex
```

Prebuilt binaries are published for Linux x86_64 and Windows x86_64, and the installers check them against `SHA256SUMS.txt` before installing. On macOS and Linux ARM64 the installer builds from source, so it needs `git` and a Rust toolchain. You can also grab a binary from the [releases page](https://github.com/JayCommit/tusage/releases) or build it yourself:

```bash
cargo build --release   # binary lands in target/release/tusage
```

The installer puts the binary in `~/.local/bin` (Linux, macOS) or `%LOCALAPPDATA%\Programs\tusage` (Windows) and adds that directory to your PATH. Set `TUSAGE_INSTALL_DIR` to change it.

## Usage

```bash
tusage                              # collect from everything found, then summarise
tusage -v                           # also list the locations it checked and skipped
tusage discover                     # inventory only
tusage scan --only claude-code,codex-cli   # local tool logs only, optionally a subset
tusage collect --html report.html   # collect and write an offline HTML dashboard
tusage collect --sync-api           # opt in to developer usage APIs as well
tusage import <file>                # import a chat export, usage CSV or log directory
tusage summary --by model           # group by provider, source, model, day, month or year
tusage export csv --out usage.csv   # export as html, csv or json
tusage paths                        # database location and detected tool directories
tusage reset --yes                  # wipe the tusage database
```

`summary` and `export` accept `--provider`, `--source`, `--model`, `--since` and `--until` filters. `--db <path>` points any command at a different database.

## What it finds

### Tools and IDEs

| Tool | Where it looks | Accuracy |
|---|---|---|
| Claude Code | `~/.claude/projects/**/*.jsonl`, `$CLAUDE_CONFIG_DIR/projects` | Exact |
| OpenAI Codex CLI | `~/.codex/{sessions,archived_sessions}/**/*.jsonl`, `$CODEX_HOME` (delta-deduped) | Exact |
| Grok Build CLI | `~/.grok/sessions/**`, `$GROK_HOME/sessions` | Exact / Est |
| Grok Bot | `~/.grokbot/`, `%APPDATA%/Grok Bot`, `%LOCALAPPDATA%/Grok Bot` | Exact / Est |
| Cursor | `Cursor/User/**/state.vscdb`, `~/.cursor/projects/*/agent-transcripts`, `~/.cursor/chats/*/store.db`, billing CSV | Exact / Est |
| Windsurf | `Windsurf/User/**/state.vscdb` | Exact / Est |
| Google Antigravity | `~/.gemini/antigravity/conversations/*.db`, `~/.gemini/antigravity/brain/**`, `~/.gemini/antigravity-{ide,cli}` | Exact / Est |
| Gemini CLI | `~/.gemini/{tmp,chats,sessions,history}` | Exact / Est |
| OpenCode | `~/.local/share/opencode/` (`storage/message/**/*.json`, `opencode.db`) | Exact |
| Cline, Roo Code, Kilo Code | `tasks/*/ui_messages.json` in VS Code, Insiders, Cursor, Windsurf, VSCodium and Antigravity | Exact |
| GitHub Copilot Chat | VS Code-family `chatSessions/*.{jsonl,json}` and `emptyWindowChatSessions` | Exact / Est |
| `llm` (Simon Willison) | `io.datasette.llm/logs.db` | Exact / Est |
| Continue.dev | `~/.continue/dev_data/*.jsonl`, `sessions/*.json` | Exact / Est |
| Aider | `.aider.analytics.jsonl`, `.aider.chat.history.md` | Exact / Est |
| LM Studio | `~/.lmstudio/conversations/*.conversation.json` | Exact / Est |

`Exact` means the tool recorded token counts. `Est` means tusage had to estimate them.

API costs are estimates based on list prices checked on 2026-12-09. Subscriptions such as Cursor, Copilot and ChatGPT Plus are billed by plan, not per token.

A `*` next to a cost means some usage was priced at the provider's default rate because its model is missing from the price table.

### Chat exports

Drop an export into `~/Downloads` or run `tusage import <file>`. It detects `.zip`, `.json` and `.csv` for ChatGPT, Claude.ai, Grok, Google Gemini Takeout and the Cursor billing CSV. Pass `--no-downloads` to `collect` to skip the Downloads scan.

Consumer exports don't include server-side token counts, system prompts, tool calls or hidden reasoning. tusage tokenizes the exported text locally (BPE via `tiktoken-rs`) and marks those rows `Est`. Treat them as lower bounds.

## Network use

`tusage` and `tusage collect` don't make network requests. Only `tusage collect --sync-api` and `tusage sync-api [provider]` do. They read API keys from environment variables or from the local auth files of tools you already use (`~/.codex/auth.json`, `~/.grok/auth.json`, `~/.local/share/opencode/auth.json`, `io.datasette.llm/keys.json`, `~/.aider.conf.yml`, `~/.continue/config.json`), read-only, and fetch usage from:

- OpenRouter Activity API
- OpenAI Organization Usage API
- Anthropic Admin Usage API

Keys are never printed, logged or stored.

Organization-level APIs report everything billed to that key, which can overlap with local logs from tools using the same key (Claude Code, Codex, Aider, `llm`, Continue). If you sync APIs and scan locally, compare with `tusage summary --by source` or filter with `--source`.

## Privacy

- No telemetry, analytics or crash reporting.
- The database is created with `0600` permissions in a `0700` directory on Unix. `tusage paths` shows where it is.
- It stores usage metadata only: `id`, `timestamp`, `provider`, `source`, `source_kind`, `model`, input, output, cache read, cache write and reasoning token counts, `cost_usd`, `cost_is_fallback`, `accuracy`, and optionally `session_id`, `project` and `title`. Conversation text and credentials are never written to it.
- `tusage reset --yes` deletes the database. Your tools' own logs and exports aren't touched.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security issues privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
