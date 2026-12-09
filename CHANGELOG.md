# Changelog

Notable changes to tusage. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Security
- Upgraded `zip` to 9.x (RUSTSEC-2026-0367, -0368, -0369, -0429, -0545, -0548) and `rusqlite` to 0.43, which bundles a patched SQLite (RUSTSEC-2026-0459).
- Replaced the unmaintained `chrono` crate with `jiff` (RUSTSEC-2026-0543).

### Added
- The summary says how many files and lines were skipped because they couldn't be read or parsed. `-v` lists examples.
- Costs priced with a provider's default rate, because the model isn't in the price table, are marked with `*` in the terminal and HTML reports and flagged as `cost_is_fallback` in CSV and JSON.
- `cargo audit`, Windows and MSRV jobs in CI, and a smoke test of the release binary.
- `rust-version = "1.89"` in `Cargo.toml`.

### Changed
- Model names are normalized before storing and pricing, so `claude-3-7-sonnet-20250219`, `claude-3.7-sonnet` and `anthropic/claude-3.7-sonnet` are one model.
- The price table was refreshed against the providers' pricing pages on 2026-12-09. Opus 4.5 and later and Haiku 4.5 were priced at older rates before.
- SQLite databases from IDEs are copied, together with their `-wal` and `-shm` files, and read from the copy.
- Local logs are re-parsed once after upgrading so stored rows pick up the new model names and prices.

## [0.0.1] - 2026-12-09

First public version.

[Unreleased]: https://github.com/JayCommit/tusage/compare/920347a...HEAD
[0.0.1]: https://github.com/JayCommit/tusage/commit/920347a
