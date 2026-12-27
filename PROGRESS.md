# VEYQO Progress

Milestone tracking for VEYQO development. Updated when a milestone step is
completed, per CONTRIBUTING.md section 6.

## Completed

| Milestone | Description | PR |
|-----------|-------------|----|
| Core types | `Run`, `Task`, `Employee`, `Session`, `Event` records with IDs, status state machines, and typed errors | — |
| Configuration | TOML `Config` with `deny_unknown_fields`, validation, safe defaults, and unit tests | — |
| SQLite storage | `Database` with migrations, runs/tasks/events CRUD, dependency replacement | — |
| CLI foundation | `veyqo` binary with `init`, `doctor`, `config check`, `run`, `status`, `task`, `team`, `runs`, `logs`, `report`, `approve/reject`, `stop` | #1 |
| Agent adapters | `fake` built-in agent + generic `CommandAgent` wrapping any agent CLI (`opencode`, `codex`, `claude`, `gemini`, `freebuff`) | — |
| Model providers | `ModelProvider` trait, OpenAI-compatible HTTP client, fake provider for tests | — |
| Orchestration | `BossPlanner` (deterministic + model-backed), plan validation (no cycles, bounded depth/size, capability checks), execution engine with retries, approvals, verification commands | feat:Harness |
| CI quality gates | `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test` all passing | #2 |

## In Progress

None.

## Upcoming

| Milestone | Description | Notes |
|-----------|-------------|-------|
| Web dashboard | Axum-based web server for remote control (advertised in README, `ServerConfig` exists, no server code yet) | `apps/web/` only has a favicon |
| PROGRESS.md | This file — milestone tracking requested by CONTRIBUTING.md section 6 | — |
| Model provider retries | Retry on malformed Boss plan JSON instead of hard failure | Improves Boss resilience |
| Multi-run concurrency | Run multiple objectives concurrently instead of one at a time | Currently single-run-at-a-time |
| Approval UI | Web or CLI improvements for pending approvals beyond `approve`/`reject` | Requires dashboard or terminal UI |

## Known Gaps

- Two `panic!` calls in `crates/veyqo-orchestrator/src/engine.rs` test match arms (CONTRIBUTING.md bans panic on runtime values)
- Boss plan JSON parse failures have no repair loop
- No `PROGRESS.md` until this file is created
