# Contributing to tusage

Thank you for your interest in contributing to tusage!

## Prerequisites

- [Rust](https://rustup.rs) 1.89 or newer (the `rust-version` in `Cargo.toml`), with `rustfmt` and `clippy`
- A C compiler (`cc` / `build-essential` on Linux, Xcode Command Line Tools on macOS, or MSVC/MinGW on Windows) for compiling the bundled SQLite crate

## Local Development Workflow

Before opening a pull request, please ensure your changes pass formatting, linting, and all tests:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

To build an optimized release binary:

```bash
cargo build --release
```

## Updating the README screenshot

`docs/screenshot.png` is generated from made-up logs, never from real usage. Run `scripts/screenshot/make.sh` to rebuild it after changing the terminal report. It needs `python3` with Pillow and the DejaVu Sans Mono font.

## Adding or Updating a Collector

1. Implement the parser in `src/collectors/` using shared helpers in `src/collectors/common.rs` (for safe read-only SQLite access, canonical provider names, and deterministic event IDs).
2. Register candidate discovery paths in `src/paths.rs` and wire them into `src/discovery.rs`, `src/pipeline.rs`, and `src/main.rs`.
3. Add unit tests using small, synthetic, anonymized fixtures — **never commit real user transcripts, local databases, or API keys**.
4. Update the collector table in `README.md` with accurate paths and `Exact` / `Exact / Est` accuracy labels.
5. If local log parsing accuracy changes materially, bump `CURRENT_PARSER_VERSION` in `src/db.rs` so existing users get an automatic clean refresh of `local_log` rows.

## Pull Request Guidelines

- Keep changes focused and well-scoped.
- Describe the motivation, behavior changes, and how you tested them in the PR description.
- All PRs must pass CI (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`).
- Never report security vulnerabilities in public issues or PRs — see [SECURITY.md](SECURITY.md).

## License

By contributing to tusage, you agree that your contributions will be licensed under the [MIT License](LICENSE).
