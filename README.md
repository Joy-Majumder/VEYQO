<div align="center">

<img src="assets/logo/veyqo-logo.png" alt="VEYQO logo" width="160" />

# VEYQO

**One owner. One AI boss. An entire workforce of agents.**

A lightweight, local-first Rust control plane for coordinating AI agents.

</div>

---

VEYQO is a local-first, Rust-powered control plane for coordinating AI agents.
You give one objective to a **Boss** agent. The Boss plans the work, delegates
subtasks to specialized AI employees, supervises execution, checks the results,
and gives you one final report.

VEYQO is not another model and not a chat wrapper. It is the layer that runs
around agents: it manages tasks, dependencies, sessions, permissions, approvals,
resources, events, and reports.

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
  APIs are the default. No GPU, no Docker, no local model and no background
  dashboard are required.
- **Recoverable and observable.** State and events are stored. You can see what
  ran, why, and what evidence supports a completed task.
- **CLI-first, remote-ready.** Use the terminal for everything. Optionally start a
  secured web dashboard and monitor or control runs from your phone or another
  computer while agents keep running on the host machine.

## How it works

```text
Owner
  |
CLI / Web dashboard
  |
Boss agent  ──>  plans and delegates
  |
Task graph + scheduler
  |
AI employees (adapters: coding agents, custom agents, model workflows)
  |
Policy, approvals, audit, events, reports
  |
SQLite on your machine
```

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

## Project status

VEYQO is in early development. This repository contains the product blueprint
and the first code foundations. Features are added milestone by milestone and
are only listed as available after they are built and tested.

## Technology

Rust · Tokio · Axum · SQLite · TOML configuration · CLI with Clap · lightweight
web dashboard (optional)

## Repository layout

```text
assets/logo/           Brand logo and icon files
crates/veyqo-core      Shared types, IDs, errors, interfaces
crates/veyqo-cli       Terminal interface (binary: veyqo)
adapters/              Model and agent adapter implementations
apps/web/              Optional responsive web dashboard
config/                Default configuration and policies
docs/                  Architecture, security, and usage guides
examples/              Sample projects
tests/                 Integration tests and fixtures
```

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

**VEYQO** — One owner. One AI boss. An entire workforce of agents.

</div>
