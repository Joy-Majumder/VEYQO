# Compatibility policy

VEYQO is pre-1.0. Interfaces may change between minor versions. This policy
says what users can expect and what changes need a note in the changelog and
`PROGRESS.md`.

## Project configuration

- `veyqo.toml` uses explicit tables and rejects unknown fields. A config file
  that validates with one version stays valid when new optional fields are
  added.
- Removed or renamed fields need a deprecation note in the README and the
  progress log.
- New agent presets, provider kinds, and adapter fields are additive.

## Model providers and agent adapters

- A provider name or agent preset keeps its meaning. A configured
  `[providers.<name>]` entry always wins over a built-in name.
- Adapter event kinds and request fields can grow. Existing fields keep their
  meaning.
- API keys stay in environment variables. No update should require putting a
  secret in `veyqo.toml`.

## Storage

- SQLite migrations in `crates/veyqo-storage/migrations/` are append-only.
- A newer VEYQO may add tables or columns. It must open and read a database
  created by an older version.
- Downgrading after a schema change is not supported. Back up `.veyqo/veyqo.db`
  before you move a project between versions.

## HTTP API and dashboard

- The JSON API lives under `/api/v1`. Existing route shapes stay compatible
  within a minor version.
- The dashboard is served by the same binary. It has no external dependencies
  and keeps a strict Content Security Policy.
- Responses never include provider API keys.

## Platform support

The CI workflow checks format, lint, and tests on Linux, macOS, and Windows.
Linux and macOS are the primary targets. Windows is tested but may miss
platform-specific process behavior. Report a bug with the OS, Rust version,
and the failing command.

## Releases

The version comes from the workspace `Cargo.toml`. Release builds must pass:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --check apps/web/app.js apps/web/sw.js
```

Record user-visible changes in `PROGRESS.md` under the newest date.
