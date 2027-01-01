# Architecture overview

VEYQO is a lightweight modular monolith in Rust. One process runs the CLI, the
orchestrator, and (when started) the local web server. SQLite stores state on
your machine. No database server, GPU, Docker, or local model is required.

## Crates

| Crate | Responsibility |
| --- | --- |
| `veyqo-core` | Shared types: IDs, config, runs, tasks, status machines, errors, events, sessions |
| `veyqo-storage` | SQLite database, migrations, and record persistence |
| `veyqo-models` | Model provider trait, fake provider, OpenAI-compatible, Anthropic, and Gemini clients |
| `veyqo-tools` | Read-only filesystem and Git tools, MCP stdio bridge, workspace context assembly |
| `veyqo-agents` | Agent adapter trait, fake agent, command agent, model-backed agent, presets |
| `veyqo-orchestrator` | Boss planner, plan validation, scheduler, run engine, approvals, verification, reports |
| `veyqo-server` | Axum JSON API, token sign-in, SSE stream, embedded web dashboard |
| `veyqo-cli` | Clap commands, styled output, live progress, TUI, server control |

The web client lives in `apps/web/` as plain HTML, CSS, and JavaScript. It has
no build step and no external requests. The server embeds the files at compile
time.

## Execution flow

1. `veyqo run` creates a run, then asks the Boss planner for a task plan.
2. Without `[boss] provider` the planner uses a small deterministic plan. With
   a model provider it sends the objective and employee list to the model and
   parses the JSON plan.
3. The orchestrator validates the plan: unique keys, known dependencies, no
   cycles, size limits, and capabilities that an enabled employee can provide.
4. Tasks are stored with their dependencies. The scheduler promotes a task to
   `queued` when all dependencies complete.
5. A task that requires approval moves to `waiting_for_approval` and the run
   waits for the owner. Approving continues the run; rejecting fails it.
6. Runnable tasks are assigned to available employees by capability match.
   Bounded concurrency and retries come from `[resources]` and `[workforce]`.
7. The adapter runs one task attempt. The engine stores `Started`, `Output`,
   and `Finished` events, a session record, and the last output line as the
   agent claim. Model-backed agents can inspect the workspace through read-only
   tools and selected context when `[tools] enabled = true`.
8. If the agent succeeds, the harness runs `[verification]` commands in the
   workspace. A non-zero exit fails the task.
9. The engine stores verification evidence, observed results, and a report
   that separates claims from checks.
10. Pause and cancel stop the loop at its next check. Tasks left in `running`
    by a crashed process are failed on the next run and go through retry rules.

## State and events

SQLite lives at `.veyqo/veyqo.db` next to `veyqo.toml`. Migrations are stored
in `crates/veyqo-storage/migrations/` and recorded in `schema_migrations`.
Events are append-only. The CLI, TUI, and web dashboard read the same database,
so changes in one interface show up in the others.

## Web server

`veyqo server start` binds to loopback by default. The browser signs in with
the access token and receives an HttpOnly, SameSite=Strict cookie. Scripts can
use `Authorization: Bearer <token>`. Every route except `GET /api/v1/health`
needs auth. Browser writes from another origin are refused. Live updates come
from `GET /api/v1/events/stream` (Server-Sent Events). Provider keys stay in
the host environment and never reach the browser.

## Trust boundaries

- The owner, `veyqo.toml`, and environment variables are trusted input.
- The model plan, agent output, and repository files are untrusted data. The
  orchestrator validates plans and records claims separately from checks.
- Agent CLI processes and MCP servers are not sandboxed. Command agents start
  in the workspace folder, and built-in tools stay inside it, but all
  processes run as your OS user. Use OS controls for untrusted code.
- The built-in web server does not terminate TLS. Use a private network or an
  HTTPS reverse proxy for remote access.
