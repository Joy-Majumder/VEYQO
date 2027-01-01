# VEYQO Progress Log

This file records what I am doing and what I have done.
Newest entries are at the top.

## Current work

- No task in progress.

## Done

### 2027-01-01 — Workspace tools and context for model-backed employees

- New `veyqo-tools` crate with controlled, read-only tools for model-backed
  employees. Built-ins: `read_file` (numbered lines, range, size limit),
  `list_files` (skips `.git`, `.veyqo`, `node_modules`, `target`),
  `search_files` (case-insensitive literal search), and Git read tools
  `git_status`, `git_diff`, `git_log`. Paths reject absolute paths, `..`, and
  symlink escapes; results are cut at 12,000 characters.
- MCP bridge over stdio (newline-delimited JSON-RPC 2.0): starts the server,
  sends `initialize`, `notifications/initialized`, then `tools/list` or
  `tools/call`, with a 30 second timeout per request and cleanup afterwards.
  MCP tools are named `mcp__<server>__<tool>`. Tool allowlist supports exact
  names and prefix patterns (`git_*`, `mcp__docs__*`, `*`).
- Targeted context assembly: selects workspace files by task keywords, skips
  large/binary files and ignored folders, and adds short excerpts under a
  6,000 character budget.
- Config: new `[tools]` table in `veyqo-core` (`enabled` default false,
  `allowed`, `max_steps` 1..=32, `context_files` 0..=20, `mcp` servers with
  `command`, `args`, `enabled`). Validation and config tests added.
  `config/default.toml` has a commented tools example.
- `ModelAgent`: new `with_tools` option. When enabled, it adds selected
  context to the prompt, lists tools in the system prompt, and runs a bounded
  tool loop where one JSON reply calls one tool. Tool activity is recorded as
  `[tool]` and `[tool result]` output lines. Tool errors go back to the model;
  hitting the step limit fails the task. Timeout stays one deadline across
  all steps. `build_adapter` passes `config.tools` to model adapters.
- CLI: `veyqo doctor` reports tool settings and fails when an enabled MCP
  server program is not on `PATH`. Docs: new `docs/tools.md`; configuration,
  architecture, adapter, roadmap, README, and CHANGELOG updated.
- Tests: 17 new tests (13 `veyqo-tools`, 1 config, 3 model-agent).
  `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets
  -- -D warnings`, `cargo test --workspace` (150 tests), and
  `node --check apps/web/app.js apps/web/sw.js` pass.
- Not checked: real MCP servers with a real model (tests use a mock `sh`
  server and a scripted provider), and the browser dashboard was not touched.

### 2027-01-01 — v1.0 completion: conformance tests, release process, docs, changelog

- Added adapter conformance suites: `crates/veyqo-models/tests/conformance.rs`
  checks the provider contract (text, model, usage, request contents, HTTP
  errors to `HarnessError::Model`, provider resolution and env names) for the
  fake, OpenAI, Anthropic, and Gemini providers;
  `crates/veyqo-agents/tests/conformance.rs` checks presets, custom adapter
  overrides, the event order and failed-run contract, and the command, fake,
  and model agents.
- Made the `[security]` approval policy flags active: new
  `SecurityConfig::requires_approval_for` matches task text against the
  destructive, deployment, and external-network keyword lists. The planner
  and `veyqo task create` use it so sensitive tasks wait for approval even
  when the plan does not ask for it. Tested in core, orchestrator, and CLI
  paths.
- Release process: new `.github/workflows/release.yml` (tags `v*`; tests,
  release build, and GitHub release assets for Linux x86_64, macOS arm64, and
  Windows x86_64) and `docs/release.md` (versioning, checklist, publish,
  rollback). Added `CHANGELOG.md` for 0.1.0.
- Public docs completed: `docs/installation.md`, `docs/configuration.md`,
  `docs/architecture.md`, `docs/troubleshooting.md`, `docs/roadmap.md` with
  milestone status and post-1.0 items. README gets an install note, a
  Documentation index, and updated status.
- Checks: `cargo fmt --all -- --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo test --workspace` (133 tests), and
  `node --check apps/web/app.js apps/web/sw.js` pass. Both workflow YAML files
  parse.
- Not done: the release tag and GitHub release workflow were not run; the
  workflow was checked by local YAML parse only.

### 2027-01-01 — Security review of API, sign-in, and approval paths

- Reviewed the server routes, token sign-in, sessions, origin checks, approval
  and control endpoints, setup routes, and server bind rules. Added
  `docs/security-review.md` with the checks, fixes, and residual risks.
- Hardening changes: `POST`/`DELETE /api/v1/auth/session` now run the origin
  check; the session cookie gets `Secure` when the request came over HTTPS
  (an `https://` Origin or `X-Forwarded-Proto: https`); every `/api/v1`
  response gets `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
  and `Referrer-Policy: no-referrer`. Remote-access security notes updated.
- New API test `api_security_headers_and_cookie_origin_checks` covers
  cross-origin sign-in and sign-out refusal, the HTTPS Secure cookie, and the
  API response headers.

### 2027-01-01 — Multi-provider AI APIs, model-backed employees, setup UI

- Model providers now cover native Anthropic (Messages API) and Google Gemini
  (`generateContent`), plus OpenAI, OpenRouter, Ollama, and OpenAI-compatible
  endpoints. Any other API can be configured as a named
  `[providers.<name>]` entry with `kind`, `base_url`, and `api_key_env`. A
  `boss.api_key_env` field chooses a custom key variable without a provider
  table.
- New model-backed employee adapter: `agent = "model"` runs tasks through the
  `[boss]` provider and model, and `[adapters.<name>]` with `provider` and
  `model` gives an employee its own model. `ModelAgent` streams the reply,
  fails on provider errors or timeout, and the harness still runs verification
  commands. This makes the full workflow runnable with only an API key.
- CLI: `veyqo model list` shows built-in and configured providers with key
  status (names only). `veyqo model test [--provider --model --base-url
  --api-key-env]` sends a short prompt and prints the reply. `veyqo doctor`
  checks the new providers and model adapters.
- Web dashboard: new **Setup** dialog (top bar) shows planner mode, provider,
  model, key readiness, provider inventory, team adapters, and verification
  commands. A **Test model** button calls `POST /api/v1/setup/test-model`.
  `GET /api/v1/setup` returns the same safe data. Overview adds a Planner row.
- Docs and roadmap work: new `docs/model-providers.md`,
  `docs/agent-adapters.md`, and `docs/compatibility.md`; runnable example
  configs in `examples/basic-agent` and `examples/multi-agent`;
  cross-platform CI workflow in `.github/workflows/ci.yml`. README and
  `config/default.toml` comments updated.
- Tests: Anthropic and Gemini request/response mocks, provider resolution,
  config validation, model adapter resolution and execution, end-to-end
  model-backed run in the orchestrator, CLI model list/test and model
  workflow, and API setup/test-model endpoints.

### 2026-12-31 — Pause runs, PWA shell, remote-access guide (v0.8 complete)

- Pause and resume runs: `Harness::pause_run` transitions a running run to
  `Paused` and records a `run_paused` event; the engine loop stops at its next
  check with `RunOutcome::Paused`. `Harness::resume_run` marks a paused run as
  running again and records `run_resumed`. `execute_run` no longer resumes a
  paused run on its own, so a pause during planning stays in effect.
- CLI: `veyqo pause <RUN_ID>`; `veyqo runs resume` now calls `resume_run`
  first. TUI outcome text handles the paused state.
- API: `POST /api/v1/runs/{id}/pause` (auth and same-origin checks). Resume
  now uses `resume_run` before the background worker starts.
- Web dashboard: a Pause run button shows while a run is running; Resume
  appears when it is paused. A service worker (`apps/web/sw.js`, served at
  `/sw.js`) caches the app shell and always fetches API calls from the
  network. CSP adds `worker-src 'self'`. The client registers the worker.
- New `docs/remote-access.md`: same Wi-Fi, private VPN/mesh (Tailscale,
  WireGuard), and HTTPS reverse-proxy deployment, plus a security checklist
  and troubleshooting. README links to it.
- Tests: engine pause/resume and waiting-run refusal, API pause/resume flow
  (auth, origin, repeat pause, resume to completed, errors, events), and the
  `/sw.js` asset. `cargo test --workspace` passes (111 tests), `cargo fmt`
  and clippy pass.

### 2026-12-31 — Web dashboard and server (draft v0.8 start)

- New crate `veyqo-server` (Axum): JSON API under `/api/v1` (health, auth
  session, runs list/create/get/cancel/resume, tasks, employees, approvals +
  decisions, reports, events) and a Server-Sent Events stream per run that
  replays after a cursor. Static web client and assets are embedded in the
  binary; assets are served with a strict CSP and no external requests.
- Auth: random 64-hex token printed by `veyqo server start` (or
  `VEYQO_SERVER_TOKEN`), browser sign-in sets an HttpOnly SameSite=Strict
  cookie (12 h, revocable, in-memory sessions), `Authorization: Bearer` for
  scripts, sign-in rate limit (5 failures, 30 s lockout), same-origin check
  on browser writes, no auth on `/api/v1/health` only.
- New responsive browser dashboard in `apps/web/` (plain HTML/CSS/JS, no
  build step, light and dark themes): sign-in screen, runs sidebar, New run
  dialog, Overview (approval cards, progress bar, task counts, team, run
  details), Tasks (claim / observed / verification evidence / error),
  live Events timeline, Report tab, approve, reject with confirm dialog,
  cancel, resume, copy report, live badge with reconnect and a 12 s polling
  fallback. Mobile layout stacks the run cards and collapses the top bar.
  PWA manifest uses the logo file from `assets/logo/`.
- CLI: `veyqo server start [--port N] [--bind ADDR]`, `veyqo server status`,
  `veyqo server stop`. The server record lives in `.veyqo/server.json`
  (pid and URL). Non-loopback binds require `[server] remote_access` other
  than `disabled`; a second start on a live server is refused. Config
  comments for `[server]` updated in `config/default.toml`.
- `veyqo-orchestrator`: split `run_objective` into `create_run` and
  `plan_and_execute` so the API can return a run ID before planning starts.
- Tests: 5 server API tests (auth, CSRF, run flow with verification, approval
  approve/reject, SSE delivery, assets). `cargo test --workspace` passes
  (108 tests), `cargo fmt --all -- --check` and clippy pass.
- Checked in a real headless Chrome via CDP at 1400×900 and 390×844, light
  and dark themes: sign-in, run switching, all tabs, approve without reload,
  reject confirm, new run live to completed, no horizontal overflow on
  mobile, no browser errors besides the expected 401 before sign-in.
- Checked CLI server flow on a real project: generated token print, status,
  stop, duplicate-start refusal, non-loopback bind refusal, unauthenticated
  401 and bearer access.

### 2026-12-31 — TUI visuals and clearer config errors

- Redesigned `tui/render.rs` visuals: header bar with a reversed VEYQO
  brand block, reversed active tab and status badges, a segmented task
  progress bar, colored task-count chips, a rule divider, task cards with a
  status-colored spine, and an event timeline with colored bullets. ASCII
  fallbacks apply when Unicode is off. Footer hints drop low-priority keys
  when the terminal is narrow.
- `veyqo` now says `no config file at <path>; run `veyqo init` ...` when
  `veyqo.toml` is missing, instead of a doubled I/O error.
- Rebuilt `target/release/veyqo`; checked the new TUI in a real PTY at
  100×30 and 72×20 (tabs, footer fit, quit, alternate-screen restore) and ran
  fmt, clippy, and the CLI tests.

### 2026-12-27 — CLI UI and terminal dashboard

- Installed the `tui-design` skill (`pageton/tui-design-skill`) and applied it
  to the CLI.
- Split the CLI into modules: `main.rs` (Clap), `project.rs`, `theme.rs`
  (capability detection, 4-color palette, symbols, display-width text
  helpers), `output.rs` (styled report, tables, doctor, task/status/log views),
  `commands.rs`, `progress.rs` (live task events for `veyqo run` on a TTY).
  ANSI output is off for pipes; `--no-color`, `NO_COLOR`, and `TERM=dumb` are
  respected. Symbols always come with words.
- Added `veyqo tui` (Ratatui + Crossterm): run sidebar, Overview / Tasks /
  Events views, contextual key hints, minimum-size message at 72×20, confirm
  dialog for reject, approve/reject in a background worker, terminal restore
  on all exit paths, auto-refresh.
- TUI architecture: `tui/app.rs` (state + pure actions/effects),
  `tui/render.rs` (pure rendering), `tui/mod.rs` (input mapping, event loop,
  worker, data loading).
- Tests: 25 new CLI unit tests (theme, output, TUI state, key mapping,
  headless TestBackend snapshots at 72×20, 100×30, 140×40, wide CJK text,
  dialog, small terminal). Verified the TUI in a real PTY (100×30): rendering,
  tab switching, quit, alternate-screen enter/leave, cursor restore.
- Updated README with the Terminal UI section, keybindings, and terminal
  requirements.

### 2026-12-27 — Quality skill applied

- read the real code paths, removed
  unused public API (`RunOutcome::as_str`, `Harness::config`,
  `Harness::project_dir`, `CommandAgent::program`), made
  `MAX_STORED_OUTPUT_LINES` and `FAKE_PLAN_JSON` private, and removed the
  unused `model` parameter from `provider_for`.
- Added `crates/veyqo-cli/tests/cli_flow.rs`: runs the built `veyqo` binary in
  a temp project (init, config check/validate, doctor, run with a verification
  command, manual approval gate, approve, report, runs list, task inspect).

### 2026-12-27 — Full CLI harness (draft steps 5–10)

- Pulled `origin/main` first (`veyqo config check` from a contributor) and
  kept it as `veyqo config check` / `config validate`.
- `veyqo-core`: added task fields `requires_approval` and `approved`, config
  `[adapters.<name>]` (`command`, `args`), `[verification] commands`,
  employee `capabilities`, `boss.base_url`, and `HarnessError::Model`.
- `veyqo-storage`: migration `0002_approvals_sessions.sql` (approval columns,
  `agent_sessions` table), session save/list methods, approval fields in task
  rows, and new tests.
- New crate `veyqo-models`: `ModelProvider` trait, `FakeModelProvider`,
  OpenAI-compatible HTTP client (`OpenAiProvider`), `provider_for` for
  `fake`, `openai`, `openrouter`, `ollama`, and `openai-compatible`; keys come
  from environment variables. Mock HTTP server tests.
- New crate `veyqo-agents`: `AgentAdapter` trait, `FakeAgent` (fails on
  `FAKE_FAIL`), generic `CommandAgent` (argument placeholders `{prompt}` and
  `{workspace}`, stdin prompt fallback, line events, timeout, stop, PID),
  presets `fake`, `opencode`, `codex`, `claude`, `gemini`, `freebuff`, and
  custom `[adapters.<name>]` resolution. `program_on_path` for `doctor`.
- New crate `veyqo-orchestrator`: plan parse/validate (unique keys, known
  dependencies, no cycles, depth and size limits, capability check), Boss
  planner (deterministic two-task plan or configured model provider),
  workforce from config, run engine (sequential or bounded parallel batches,
  retries, approval gate, cancel, crash recovery for interrupted tasks,
  verification commands in the workspace, agent sessions, events), and
  report renderer (agent claim, harness observed, verification, unresolved).
- `veyqo-cli` rewritten with Clap: `init`, `doctor`, `config check/validate`,
  `status`, `task create/list/inspect`, `team list/add`, `run`, `runs
  list/inspect/resume`, `logs`, `report`, `approve`, `reject`, `stop`.
- Updated `config/default.toml` (adapter comment block, `[verification]`),
  README quick start, agent presets, custom adapters, model provider, and
  verification sections.
- Demo run in a temp folder with the built binary: `init`, `config check`,
  `doctor`, `run` with fake agents and a verification command, custom command
  adapter over stdin, manual task with approval gate, `approve`, `reject`,
  `stop`, `status`, `runs list/inspect`, `logs`, `task list/inspect`.
- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo build`, and `cargo test --workspace` pass (74 tests: core 36,
  storage 8, models 4, agents 7, orchestrator 14, cli 5).

### 2026-12-26 — SQLite storage (draft step 4)

- Added `veyqo-core` types `Run` (with state transitions) and `Event`, plus
  `EventId`.
- Added a new `veyqo-storage` crate with SQLx and SQLite:
  - `Database::open` (creates the file and parent folder) and
    `Database::open_in_memory`; both apply migrations on open.
  - Versioned migrations tracked in `schema_migrations`, with the first
    migration in `migrations/0001_initial.sql` (runs, tasks,
    task_dependencies, events).
  - Run persistence: `save_run`, `get_run`, `list_runs`.
  - Task persistence: `save_task` (insert or update, replaces dependencies in
    one transaction), `get_task`, `list_tasks`.
  - Event persistence: `append_event`, `list_events`.
- Timestamps are stored in UTC in a fixed-width sortable form. Lists are
  stored as JSON text. Dependencies keep their order.
- Added workspace dependency `veyqo-storage`.
- `cargo test -p veyqo-core -p veyqo-storage` (33 core + 7 storage tests),
  `cargo clippy -p veyqo-core -p veyqo-storage --all-targets -- -D warnings`,
  `cargo fmt --all -- --check`, and `cargo build` pass.

### 2026-12-26 — Configuration (draft step 3)

- Added `veyqo-core` config module (`config.rs`): TOML load and parse,
  `Config::validate`, safe defaults per section, `RemoteAccess` enum, and limits.
- Validation rejects: empty required values, zero or excessive concurrency,
  zero or excessive timeouts, idle timeout above task timeout, zero port,
  unknown fields, bad remote access values, duplicate employee IDs, and more
  enabled employees than `max_employees`.
- Added `config/default.toml` template with safe defaults (fake agents, server
  off, parallel execution off). A test checks that the shipped file is valid.
- Config never holds secrets; the note says to use environment variables.
- Added `toml` dependency to `veyqo-core`.
- `cargo test -p veyqo-core` (29 tests), `cargo clippy -p veyqo-core
  --all-targets -- -D warnings`, and `cargo build` pass.

### 2026-12-26 — README AI usage note

- Added an "AI Usage" section to `README.md`: VEYQO is built with help from AI
  coding tools, and the owner reviews and approves each change.

### 2026-12-26 — Core types (draft step 2)

- `veyqo-core` now has the first shared types:
  - IDs: `RunId`, `TaskId`, `EmployeeId`, `SessionId` (UUID v4, text round-trip).
  - States: `TaskStatus`, `RunStatus`, with `can_transition_to` and `is_terminal`
    rules and text round-trip.
  - Records: `Task` (with state transition method), `Employee` (with
    `Availability` and `can_take`), `AgentSession`.
  - `HarnessError` with typed variants.
- Added unit tests for IDs, state transitions, and record behavior.
- `cargo test -p veyqo-core` (16 tests), `cargo clippy -p veyqo-core
  --all-targets -- -D warnings`, and `cargo build` pass.
- Added dependencies: `serde`, `chrono`, `thiserror`, `uuid`; dev: `serde_json`.

### 2026-12-25 — README

- Replaced the placeholder `README.md` with a product README.
- It covers the product, its principles, a simple flow, target users, status,
  and the repo layout. It shows no internal blueprint details.

### 2026-12-25 — License and project files

- Added `LICENSE` (Apache License 2.0, official text, copyright 2026
  Joy-Majumder).
- Added `CONTRIBUTING.md` (setup, code rules, PR style, license note).
- Added `SECURITY.md` (private reporting, scope, planned security model).
- Linked these files from `README.md`.

### 2026-12-25 — Logo and README layout

- Took `LogoV/VEYQO.png` and made clean square PNG files in `assets/logo/`:
  `veyqo-logo.png` (1024), icons at 512/256/64, and `social-preview.png`
  (1280×640).
- Copied the 64 px icon to `apps/web/favicon.png` for the future web app.
- Made the README header centered with the logo, title, and tagline. Added a
  small centered footer with the icon.
- Added `assets/logo/README.md` that says which file to use where.

Rule for future work: use `assets/logo/` as the only source for logo files.
Do not add new logo copies in other folders.

### 2026-12-25 — Stricter contribution and security files

- Rewrote `CONTRIBUTING.md` with strict rules: ask first for large changes,
  required quality gates, code rules, commit and PR process, rejected patterns.
- Rewrote `SECURITY.md` with a strict policy: private reporting steps, response
  targets, severity guide, in/out of scope, 12 code security rules, safe harbor.

### 2026-12-25 — Code of conduct and GitHub templates

- Added `CODE_OF_CONDUCT.md` (strict rules, reporting, enforcement actions).
- Added `.github/PULL_REQUEST_TEMPLATE.md` with required checks and checklist.
- Added `.github/ISSUE_TEMPLATE/feature_request.md` and `bug_report.md`.
- Set `blank_issues_enabled: false` in `.github/ISSUE_TEMPLATE/config.yml`.
- Linked the code of conduct from `README.md` and `CONTRIBUTING.md`.

### 2026-12-25 — Mermaid diagram in README

- Replaced the plain text flow in `README.md` with a Mermaid flowchart
  (Owner, CLI/Web, Boss, scheduler, employees, adapters, policy, records,
  SQLite).

### 2026-12-25 — README cleanup and contact email

- Removed the Repository layout section from `README.md`.

### 2026-12-25 — Minimal README

- Cut the README to a minimal, professional form: header, short overview,
  Features, Architecture (diagram + one paragraph), Technology, Status, License,
  Contributing, footer. Removed the tables and extra sections.

### 2026-12-25 — README reshape

- Fixed the centered header: it now uses HTML tags (`<h1>`, `<p>`) inside the
  centered block. Markdown headings inside raw HTML are not parsed by GitHub.
- Added a "What is VEYQO?" table, an "Execution flow" heading, and a
  Technology table.
- Changed the contact email to `joy@paperfrogs.dev` in `SECURITY.md`,
  `CODE_OF_CONDUCT.md`, and `CONTRIBUTING.md` (no email was in `CONTRIBUTING.md`).

### 2026-12-25 — Project structure (draft.md section 8 and step 1)

- Read `draft.md` (blueprint, 27 sections).
- Created the Cargo workspace at the repo root with `resolver = "3"`, edition 2024.
- Created only the two first-sprint crates:
  - `crates/veyqo-core` (library, placeholder `VERSION` constant).
  - `crates/veyqo-cli` (binary named `veyqo`, prints the version).
- Added `rust-toolchain.toml` (stable channel + rustfmt, clippy).
- Added empty folder structure with `.gitkeep` files:
  `adapters/models/{openai,anthropic,gemini,ollama}`,
  `adapters/agents/{codex,opencode,custom}`, `apps/web`, `config`, `docs`,
  `examples/{basic-agent,multi-agent}`, `tests/{integration,fixtures}`.
- Added `/target` to `.gitignore`.
- Checked that `cargo build` works.

## Next steps (from draft.md section 20 and 21)

The v1.0 roadmap is complete: model providers, model-backed employees, setup
UI, provider/adapter guides, compatibility policy, cross-platform CI, security
review, conformance tests, release workflow, changelog, and the public docs
set are done. Nothing is tagged or pushed for this batch yet.

Post-1.0 progress: the model-employee tool layer is done (read-only
filesystem and Git tools, MCP stdio bridge, context assembly, `[tools]`
config, `veyqo doctor` checks, docs). Remaining work from `docs/roadmap.md`:

1. Write/edit tools and Git write tools with approval gates.
2. Isolated Git worktrees per concurrent task and integration steps.
3. OS-level sandboxing for command agents and MCP servers, plus reliable secret
   redaction in logs and events.
4. Performance measurements on low-end hardware.
5. Optional hosted HTTPS deployment with multi-user roles.

Release step when ready: bump the version if needed, move `CHANGELOG.md`
"Unreleased" entries, tag `v0.1.0`, and push the tag to run the release
workflow.
