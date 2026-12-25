# Supply-chain checks

Local and CI gates for Rust dependencies.

Requires once: `cargo install cargo-audit cargo-deny`

```bash
make audit   # cargo audit
make deny    # cargo deny check (deny.toml)
```

Add a documented ignore only when an advisory is accepted with a written reason.
Keep vulnerability and unmaintained IDs aligned between `.cargo/audit.toml` and `deny.toml`.

Accepted advisories are listed in those two files. Typical cases are transitive pins with no compatible upstream release (actix-http / h2 0.3, actix-web / cookie 0.16, wasmer / shared-buffer / memmap2 0.6) and unmaintained crates still required by wasmer, cron, serde_yaml, or scraper. `RUSTSEC-2026-0186` (memmap2 unsound) is ignored in `.cargo/audit.toml` only.

## GitHub Dependabot

Public-repo free settings (org): Dependabot alerts, Dependabot security updates, secret scanning, and push protection.

Version bumps: `.github/dependabot.yml` (weekly Cargo and Actions). Review those PRs like any other dependency change; local `make audit` / `make deny` remain the merge gates.

Dependabot version updates ignore semver-major bumps; majors are intentional upgrades, not weekly noise.
