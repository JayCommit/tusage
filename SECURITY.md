# Security Policy

## Supported Versions

Security fixes are applied to the latest release and the `main` branch. Older pre-release builds are not patched retroactively.

| Version | Supported |
| --- | --- |
| Latest release / `main` | Yes |
| Older releases | No |

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public issues or pull requests.

Instead, use [GitHub private vulnerability reporting](https://github.com/JayCommit/tusage/security/advisories/new): open the **Security** tab and choose **Report a vulnerability**.

Please include as much of the following as possible:
- A clear description of the vulnerability and its potential impact
- Steps to reproduce or a minimal proof-of-concept
- Affected tusage version, OS, and installation method
- Any suggested mitigation or patch (optional)

We aim to acknowledge security reports within 72 hours and provide a timeline for remediation once confirmed.

## Security Model & Practices

- **Offline by default**: Running `tusage` performs purely local read-only scanning. Outbound network requests only happen when you explicitly pass `--sync-api` or run `tusage sync-api`.
- **Credential handling**: When API sync is explicitly requested, tusage reads API keys from environment variables or supported local CLI credential files strictly in read-only mode. Secrets are never printed, logged, or written to the SQLite database.
- **Local storage permissions**: On Unix systems, tusage creates its data directory with `0700` permissions and its SQLite database with `0600` (owner-only) permissions.
- **Verified downloads**: The `install.sh` and `install.ps1` installers enforce HTTPS and verify downloaded release binaries against `SHA256SUMS.txt` before installing.
