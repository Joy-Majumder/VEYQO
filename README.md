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
- **Verified results:** Separate what the harness observed from what an agent
  claims.
- **Policy-enforced autonomy:** The Boss plans freely; the harness enforces
  limits and waits for approval on sensitive actions.
- **Human authority:** Set objectives, budgets, and policies. Approve, pause,
  cancel, or accept work.
- **Lightweight:** Runs on a laptop with hosted model APIs. No GPU or Docker.
- **Auditable:** Stored state and events show what ran, why, and the evidence
  behind each completed task.
- **CLI-first:** Use the terminal for everything. Start the optional web
  dashboard when you need remote control.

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

## Technology

Rust · Tokio · Axum · SQLite · TOML · Clap

## Status

Early development. Features are added milestone by milestone and listed only
after they are built, tested, and documented.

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
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

<div align="center">

<img src="assets/logo/veyqo-icon-64.png" alt="" width="36" />

<p><strong>VEYQO</strong> — One owner. One AI boss. An entire workforce of agents.</p>

</div>
