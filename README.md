<div align="center">

<img src="assets/logo/veyqo-logo.png" alt="VEYQO logo" width="140" />

<h1>VEYQO</h1>

<p><strong>One owner. One AI boss. An entire workforce of agents.</strong></p>

<p>A local-first Rust control plane for coordinating AI agents.</p>

</div>

---

VEYQO gives one objective to a **Boss** agent. The Boss plans the work,
delegates subtasks to AI employees, checks the results, and returns one final
report. VEYQO runs around the agents, not as another model: it controls tasks,
sessions, permissions, approvals, events, and reports.

## Features

- **Agent-neutral:** Connect coding agents, custom agents, and model workflows
  through adapters.
- **Controlled workspace tools:** Model-backed employees can read files,
  inspect Git state, use allowlisted MCP tools, and receive targeted context
  when `[tools]` is enabled. Tools are off by default.
- **Verified results:** Separate what the harness observed from what an agent
  claims.
- **Policy-enforced autonomy:** The Boss plans freely; the harness enforces
  limits and waits for approval on sensitive actions.
- **Human authority:** Set objectives, budgets, and policies. Approve, pause,
  cancel, or accept work.
- **Lightweight:** Runs on a laptop with hosted model APIs. No GPU or Docker.
- **Auditable:** Stored state and events show what ran, why, and the evidence
  behind each completed task.
- **CLI-first:** Use the terminal for everything. Open the built-in web
  dashboard when you want a graphical view, including from a phone on your
  network.

## Architecture

```mermaid
flowchart TD
    Owner(["Owner"])
    UI["CLI / Web dashboard"]
    Boss["Boss agent<br/>plans and delegates"]
    Graph["Task graph + scheduler"]
    Employees["AI employees"]
    Adapters["Adapters<br/>coding agents · custom agents · model workflows"]
    Control["Policy · approvals · audit"]
    Records["Events · reports"]
    DB[("SQLite on your machine")]

    Owner --> UI
    UI --> Boss
    Boss --> Graph
    Graph --> Employees
    Employees --> Adapters
    UI -. approve / cancel .-> Control
    Control -. enforces .-> Graph
    Employees --> Records
    Graph --> Records
    Records --> DB
    Control --> DB
```

You submit an objective. The Boss builds a task graph. The scheduler assigns
tasks to employees by capability and policy. VEYQO runs the agents, records
events, verifies results, and pauses gated actions for your decision.

## Quick start

Install with Cargo (`cargo install --path crates/veyqo-cli --locked`), build
from source, or download a release archive. Read
[docs/installation.md](docs/installation.md) for the full guide.

```bash
cargo build --release
./target/release/veyqo init          # create a starter veyqo.toml
./target/release/veyqo doctor        # check config, database, and adapters
./target/release/veyqo run "Build a small TODO CLI in Rust"
./target/release/veyqo report        # claims, evidence, unresolved items
./target/release/veyqo tui           # open the live terminal dashboard
./target/release/veyqo server start  # open the web dashboard in a browser
```

Run state, events, and reports live in `.veyqo/veyqo.db` next to `veyqo.toml`.

Common commands:

| Command | What it does |
| --- | --- |
| `veyqo init` | Create a starter `veyqo.toml` |
| `veyqo doctor` | Check config, storage, adapters, and model keys |
| `veyqo model list` | List model providers and API key status |
| `veyqo model test [--provider P]` | Send a short prompt to check a model API |
| `veyqo config check` | Validate a config file |
| `veyqo run [OBJECTIVE] [--file FILE]` | Plan and run an objective |
| `veyqo status` | Show the latest run at a glance |
| `veyqo tui` | Open the live terminal dashboard |
| `veyqo server start/status/stop` | Start, check, or stop the web dashboard server |
| `veyqo task create/list/inspect` | Manage tasks by hand |
| `veyqo team list/add` | List or add employees in `veyqo.toml` |
| `veyqo runs list/inspect/resume` | List, inspect, or continue runs |
| `veyqo logs [RUN_ID]` | Show stored events for a run |
| `veyqo report [RUN_ID]` | Print the execution report |
| `veyqo approve <TASK_ID>` / `reject <TASK_ID>` | Decide tasks that wait for approval |
| `veyqo pause <RUN_ID>` | Pause a running run (continue with `veyqo runs resume`) |
| `veyqo stop <RUN_ID>` | Cancel a run and its unfinished tasks |

## Terminal UI

`veyqo tui` opens a dashboard with three views: **Overview** (run state and
items that need you), **Tasks** (each task with its claim, observed result, and
evidence), and **Events** (the event log). The dashboard needs an interactive
terminal of at least **72 × 20** characters. Below that size it shows a
minimum-size message.

| Key | Action |
| --- | --- |
| `↑` `↓` or `k` `j` | Select a run or task, or scroll the content |
| `Tab` | Switch focus between the run list and the content |
| `←` `→` or `h` `l` | Previous or next view |
| `1` `2` `3` | Jump to Overview, Tasks, or Events |
| `a` | Approve the selected task that waits for approval |
| `x` | Reject the selected task (asks for confirmation with `y` / `n`) |
| `r` | Refresh now (data also refreshes every 2 seconds) |
| `PageUp` `PageDown` | Scroll a page |
| `Esc` | Return focus to the run list |
| `q` or `Ctrl+C` | Quit and restore the terminal |

Approve and reject run the agents in a background worker, so the dashboard
stays responsive. The terminal is restored on normal exit, errors, and
panics. Mouse input is not supported. Right-to-left text depends on your
terminal emulator.

All other commands print plain, script-friendly output when stdout is not a
terminal. On a terminal they use a small color palette and symbols; color is
never the only signal. Set `--no-color`, `NO_COLOR`, or `TERM=dumb` to turn
color off. `veyqo tui` refuses to start on a non-terminal stdout or with
`TERM=dumb` and points to `veyqo status`, `veyqo runs list`, and `veyqo report`.

## Web dashboard

`veyqo server start` starts a local web server (default
`http://127.0.0.1:7331`, from `[server]` in `veyqo.toml`) and prints an access
token. Open the address in a browser and sign in with the token.

The dashboard works on desktop and phone screens:

- **Runs sidebar:** every stored run with its status and task counts.
- **Overview:** approvals that need you, a progress bar, task counts, the
  team, and run details.
- **Tasks:** each task with its agent claim, harness-observed result,
  verification evidence, and error.
- **Events:** the live event timeline, updated over Server-Sent Events.
- **Report:** the same execution report as `veyqo report`.
- **Setup:** see the planner mode, provider, model, API key status (names
  only), team adapters, and verification commands. A **Test model** button
  sends one short prompt to the configured planner model.
- Start a new run, approve or reject waiting tasks, and pause, resume, or
  cancel runs. Changes made by the browser show up in the CLI, and the other
  way around, because both use the same database.
- Installable: the dashboard is a Progressive Web App. It caches its own
  files, so the app opens without a network; runs, events, and reports still
  come from the server.

`veyqo server status` checks whether the server answers. `veyqo server stop`
stops a server started from the same project.

Security defaults:

- The server binds to loopback only, and every API call needs the token.
  A browser sign-in uses an HttpOnly, SameSite=Strict session cookie that
  lasts 12 hours. Scripts can send `Authorization: Bearer <token>` instead.
- Failed sign-in attempts are rate limited, and browser writes from another
  origin are refused. Provider API keys stay on the host and never reach the
  browser.
- Set `VEYQO_SERVER_TOKEN` to choose your own token instead of a random one.
- To reach the dashboard from another device, set `[server] bind_address`
  (for example `0.0.0.0`) and `remote_access` to `local` (trusted Wi-Fi) or
  `private` (VPN or mesh network such as Tailscale). Put the server behind
  HTTPS for any other network. The server refuses a non-loopback bind while
  `remote_access = "disabled"`. Read
  [docs/remote-access.md](docs/remote-access.md) for the phone and private
  network steps.

The JSON API lives under `/api/v1` (`health`, `auth/session`, `runs`,
`runs/{id}`, `runs/{id}/pause`, `runs/{id}/resume`, `runs/{id}/cancel`,
`tasks`, `employees`, `setup`, `setup/test-model`, `approvals`,
`approvals/{task_id}/decision`, `reports/{run_id}`, `events`, and
`events/stream`).

## Connect an agent

Set an employee's `agent` field to a built-in preset:

| Preset | Command it runs |
| --- | --- |
| `fake` | Built-in fake agent for tests and offline runs |
| `opencode` | `opencode run "{prompt}"` |
| `codex` | `codex exec "{prompt}"` |
| `claude` | `claude -p "{prompt}"` |
| `gemini` | `gemini -p "{prompt}"` |
| `freebuff` | `freebuff --print --prompt "{prompt}"` (needs a Freebuff version with print mode) |
| `model` | The `[boss]` model provider and model (a model-backed employee) |

Any other agent CLI can be added as an adapter. Use `{prompt}` and
`{workspace}` as placeholders. If no argument contains `{prompt}`, the prompt
is sent on stdin.

```toml
[adapters.my-agent]
command = "my-agent"
args = ["run", "{prompt}"]
```

To let the Boss plan with a model, set a model provider. Built-in providers
are `openai`, `openrouter`, `anthropic`, `gemini`, `ollama`, and
`openai-compatible`. API keys come from environment variables such as
`VEYQO_OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, or `GEMINI_API_KEY`.

```toml
[boss]
provider = "openai"
model = "gpt-4o-mini"
```

Any other AI API can be added as a named provider. This works for OpenAI-
compatible endpoints, and `kind` can also be `anthropic`, `gemini`, `openai`,
`openrouter`, or `ollama`:

```toml
[boss]
provider = "deepseek"
model = "deepseek-chat"

[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "DEEPSEEK_API_KEY"
```

Employees can use a model API directly instead of an agent CLI: set
`agent = "model"` to use the Boss model, or add an adapter with `provider` and
`model`.

```toml
[[employees]]
id = "writer"
role = "writer"
agent = "writer"

[adapters.writer]
provider = "anthropic"
model = "claude-sonnet-4"
```

Model-backed employees can use controlled workspace tools when
`[tools] enabled = true`: read files, list and search the workspace, inspect
Git state, and call allowlisted MCP server tools. VEYQO also adds selected
file excerpts to the task prompt. Tools are off by default. Read
[docs/tools.md](docs/tools.md) for the tool list, MCP setup, and limits.

Check a provider setup with `veyqo doctor`, `veyqo model list`, and
`veyqo model test`. Read [docs/model-providers.md](docs/model-providers.md)
for the provider guide and [docs/agent-adapters.md](docs/agent-adapters.md)
for the adapter guide.

Harness-run checks go in `[verification]`. Each command runs in the workspace
after a task succeeds; a non-zero exit fails the task.

```toml
[verification]
commands = ["cargo test"]
```

## Documentation

- [Installation](docs/installation.md)
- [Configuration reference](docs/configuration.md)
- [Workspace tools and context](docs/tools.md)
- [Architecture overview](docs/architecture.md)
- [Model providers](docs/model-providers.md)
- [Agent adapters](docs/agent-adapters.md)
- [Remote access](docs/remote-access.md)
- [Security review](docs/security-review.md)
- [Compatibility policy](docs/compatibility.md)
- [Release process](docs/release.md)
- [Roadmap and status](docs/roadmap.md)
- [Troubleshooting](docs/troubleshooting.md)
- [Changelog](CHANGELOG.md)

## Technology

Rust · Tokio · SQLite · TOML · Clap · reqwest · Axum · Ratatui · Crossterm

## Status

The v1.0 platform milestones are in place: the CLI harness, model providers,
agent adapters, model-backed employees, approvals and policy checks, retries,
verification commands, events, reports, an interactive terminal dashboard,
a local-first web dashboard with a setup view and live updates, adapter
conformance tests, cross-platform CI, security hardening, a release process,
and public docs. Hosted HTTPS deployment, multi-user access, a built-in tool
and MCP layer, and isolated Git worktrees are not built yet. Read
[docs/roadmap.md](docs/roadmap.md) for the milestone status.

## AI Usage

VEYQO is built with help from AI coding tools. The project owner sets the
direction, reviews each change, and approves what ships. AI-generated code is
held to the same standard as any other code: it must be tested, documented,
and reviewed.

## License

Apache-2.0. See [LICENSE](LICENSE).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you open a pull request.
Report security issues as described in [SECURITY.md](SECURITY.md), and follow
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Read
[docs/compatibility.md](docs/compatibility.md) for the compatibility policy,
[docs/release.md](docs/release.md) for the release process, and
[CHANGELOG.md](CHANGELOG.md) for release notes.

<div align="center">

<img src="assets/logo/veyqo-icon-64.png" alt="" width="36" />

<p><strong>VEYQO</strong> — One owner. One AI boss. An entire workforce of agents.</p>

</div>
