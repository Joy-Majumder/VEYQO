# Changelog

All notable changes to VEYQO are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project version
comes from the root `Cargo.toml`.

## [Unreleased]

### Added

- Controlled workspace tools for model-backed employees: new `veyqo-tools`
  crate with read-only filesystem tools (`read_file`, `list_files`,
  `search_files`), read-only Git tools (`git_status`, `git_diff`, `git_log`),
  a stdio MCP bridge (`mcp__<server>__<tool>`), and keyword-based context
  assembly. Tools are off by default, configured under `[tools]`, limited to
  the task workspace, and filtered by an allowlist. Model-backed employees
  run a bounded tool loop with `[tool]` and `[tool result]` output lines.
- `veyqo doctor` reports tool status and checks enabled MCP server programs on
  `PATH`.
- New `docs/tools.md` guide; configuration, architecture, adapter, and roadmap
  docs updated.

## [0.1.0] - 2027-01-01

First public alpha. The CLI harness, model providers, agent adapters, terminal
dashboard, web dashboard, and release process work end to end.

### Added

- **Core and storage:** typed IDs, run and task state machines, TOML config
  with validation and safe defaults, SQLite storage with versioned migrations,
  events, agent sessions, and approval fields.
- **Model providers:** `fake`, `openai`, `openrouter`, `anthropic`, `gemini`,
  `ollama`, and `openai-compatible`. Named `[providers.<name>]` entries and
  `api_key_env` support any other API. API keys come from environment
  variables only.
- **Agent adapters:** presets `fake`, `opencode`, `codex`, `claude`, `gemini`,
  `freebuff`, and `model`. Custom command adapters use `{prompt}` and
  `{workspace}` placeholders or standard input. Model-backed employees call a
  model provider directly through `agent = "model"` or an adapter with
  `provider` and `model`.
- **Orchestrator:** Boss planner (deterministic or model-backed), plan
  validation, dependency graph and topological order, bounded concurrency,
  retries, timeouts, approval gates, cancel, pause, explicit resume, crash
  recovery for interrupted tasks, verification commands, agent claims and
  observed evidence, and execution reports.
- **Policy:** `[security]` approval flags gate tasks whose text matches
  destructive, deployment, or external-network keywords. Plans and manual
  tasks can always require approval directly.
- **CLI:** `init`, `doctor`, `config check/validate`, `status`, `task
  create/list/inspect`, `team list/add`, `run`, `runs list/inspect/resume`,
  `logs`, `report`, `approve`, `reject`, `stop`, `pause`, `model list/test`,
  `tui`, and `server start/status/stop`. Styled output with ASCII fallback and
  script-friendly output when stdout is not a terminal.
- **Terminal UI:** Ratatui dashboard with run list, Overview, Tasks, Events,
  approve and reject actions, auto-refresh, minimum-size handling, and terminal
  restore on exit.
- **Web dashboard:** embedded Axum server with token sign-in, HttpOnly
  SameSite=Strict session cookie, rate-limited sign-in, same-origin write
  checks, JSON API under `/api/v1`, Server-Sent Events with replay, PWA
  service worker, responsive desktop and mobile layout, light and dark themes,
  and a Setup view with a model connection test.
- **Remote access:** `docs/remote-access.md` covers same Wi-Fi, private
  network or VPN, and HTTPS reverse proxy setups.
- **Security hardening:** constant-time token compare, origin checks on
  sign-in and sign-out, `Secure` cookie on HTTPS, `no-store` and `nosniff`
  headers on API responses, strict CSP, and a written security review.
- **Tooling and docs:** `veyqo doctor`, adapter conformance tests, provider
  and adapter guides, compatibility policy, release guide, example projects,
  and a cross-platform CI workflow for Linux, macOS, and Windows.

[Unreleased]: https://github.com/Joy-Majumder/VEYQO/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Joy-Majumder/VEYQO/releases/tag/v0.1.0
