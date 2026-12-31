# VEYQO Progress Log

This file records what I am doing and what I have done.
Newest entries are at the top.

## Current work

- No task in progress.

## Done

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

## Next steps (from draft.md section 21)

1. Step 2: core types in `veyqo-core` (RunId, TaskId, EmployeeId, SessionId,
   TaskStatus, RunStatus, Task, Employee, AgentSession, HarnessError).
2. Step 3: configuration loading (TOML) and validation.
3. Step 4: SQLite storage with migrations.
4. Step 5: CLI commands (`init`, `doctor`, `task create/list/inspect`, `status`).
5. Later crates (models, agents, orchestrator, ...) are added only when needed.
