#!/bin/sh
# Rebuilds docs/screenshot.png from made-up data, so no real usage ends up in the README.
# Needs python3 with Pillow and the DejaVu Sans Mono font.
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cd "$ROOT"
cargo build --quiet
BIN="$ROOT/target/debug/tusage"
DB="$WORK/demo.db"

python3 scripts/screenshot/make_demo_logs.py "$WORK/claude"
"$BIN" --db "$DB" import "$WORK/claude" --format claude-code >/dev/null
"$BIN" --db "$DB" import samples/codex_session.jsonl --format codex-cli >/dev/null
"$BIN" --db "$DB" import samples/gemini_cli_session.json --format gemini-cli >/dev/null
"$BIN" --db "$DB" import samples/cursor_usage.csv --format cursor-csv >/dev/null
"$BIN" --db "$DB" import samples/grok_export.json --format grok >/dev/null
"$BIN" --db "$DB" import samples/chatgpt_conversations.json --format chatgpt >/dev/null

"$BIN" --db "$DB" summary > "$WORK/summary.txt"
python3 scripts/screenshot/render.py "$WORK/summary.txt" docs/screenshot.png
