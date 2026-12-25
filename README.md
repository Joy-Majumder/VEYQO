<div align="center">

<img src="assets/logo/veyqo-logo.png" alt="VEYQO logo" width="150" />

<h1>VEYQO</h1>

<p><strong>One owner. One AI boss. An entire workforce of agents.</strong></p>

<p>A lightweight, local-first Rust control plane for coordinating AI agents.</p>

</div>

---

## What is VEYQO?

VEYQO is a control plane for AI agents. You give one objective to a **Boss**
agent. The Boss plans the work, delegates subtasks to specialized AI employees,
supervises execution, checks the results, and gives you one final report.

VEYQO is not another model and not a chat wrapper. It is the layer that runs
around agents. It manages:

| Area | What VEYQO controls |
| --- | --- |
| Planning | The Boss turns one objective into a task graph |
| Workforce | Employees, roles, capabilities, and availability |
| Execution | Agent sessions, processes, tools, and timeouts |
| Governance | Permissions, approvals, limits, and audit trail |
| Evidence | Events, verification checks, and final reports |
| Storage | Runs, tasks, and history saved in SQLite on your machine |

## Why VEYQO

AI tools are strong on their own, but they do not work as a team. You have to
split the work, move context between tools, track status by hand, and trust what
each agent says it did. VEYQO takes control of that coordination problem.

- **Agent-neutral.** Connect coding agents, custom agents, research agents, and
  model-backed workflows through adapters. No lock-in to one vendor.
- **Verified, not just reported.** VEYQO records what the harness observed, what
  checks it ran, and what agents only claim. "Tests passed" is not the same as a
  recorded test exit code.
- **Autonomous within policy.** The Boss plans and delegates on its own, while
  the harness enforces permissions. Sensitive actions wait for your approval.
- **Human authority.** You set objectives, policies, budgets, and limits. You
  approve, pause, cancel, and accept the work.
- **Lightweight by design.** The core runs on an ordinary laptop. Hosted model
  APIs are the default. No GPU, no Docker, no local model, and no background
  dashboard are required.
- **Recoverable and observable.** State and events are stored. You can see what
  ran, why, and what evidence supports a completed task.
- **CLI-first, remote-ready.** Use the terminal for everything. Optionally start
  a secured web dashboard and monitor or control runs from your phone while
  agents keep running on the host machine.

## How it works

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

### Execution flow

1. You submit an objective.
2. The Boss creates a plan and a task graph.
3. The scheduler matches tasks to employees by capability and policy.
4. VEYQO runs the agents, records events, and enforces limits.
5. Independent checks verify the results.
6. Gated actions wait for your decision.
7. You get a report that separates claims from verified facts.

## Who it is for

Individual developers and small technical teams who want one place to run
multiple AI tools on real work: building features, reviewing repositories,
researching approaches, fixing CI, and maintaining projects.

## Technology

| Layer | Choice |
| --- | --- |
| Language | Rust (edition 2024) |
| Async runtime | Tokio |
| HTTP API | Axum |
| Storage | SQLite |
| Configuration | TOML |
| CLI | Clap |
| Web dashboard | Lightweight responsive app, optional |

## Project status

VEYQO is in early development. This repository contains the product blueprint
and the first code foundations. Features are added milestone by milestone and
are only listed as available after they are built and tested.

## License

Apache-2.0. See [LICENSE](LICENSE).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you open a pull request.

## Security

Report a security problem privately as described in [SECURITY.md](SECURITY.md).

## Code of Conduct

All participants must follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

<div align="center">

<img src="assets/logo/veyqo-icon-64.png" alt="" width="40" />

<p><strong>VEYQO</strong> — One owner. One AI boss. An entire workforce of agents.</p>

</div>
