# Roadmap and status

This page maps the original product draft milestones to the current code. The
draft itself stays in `draft.md` as the blueprint.

## Status by milestone

| Milestone | Status | Notes |
| --- | --- | --- |
| v0.1 Foundation | Done | Workspace, core types, config, CLI, SQLite, task CRUD, docs |
| v0.2 Model runtime and Boss planning | Done | Provider interface, OpenAI-compatible, Anthropic, Gemini, Ollama, fake, plan validation |
| v0.3 Real agent runtime | Done | Command adapters, fake agent, sessions, events, timeouts, cancellation |
| v0.4 Workforce and delegation | Mostly done | Registry, capability matching, dependency graph, scheduler, bounded concurrency. Isolated Git worktrees per task are not built; tasks share the workspace |
| v0.5 Supervision and security | Mostly done | Approvals, keyword policy guard, audit events, verification, crash recovery. OS-level workspace sandbox and secret redaction are not built |
| v0.6 Context and tools | Mostly done | Read-only filesystem and Git tools, MCP stdio bridge, and targeted context assembly for model-backed employees. No write/edit tools; OS-level tool sandboxing is not built |
| v0.7 Reporting and evaluation | Done | Reports separate claims, observed events, verification evidence, and decisions; token usage when the provider reports it |
| v0.8 Remote API and mobile dashboard | Done | Axum API, auth, SSE, PWA, responsive client, remote approvals and controls, deployment guide |
| v1.0 Stable universal platform | Done | Conformance tests, docs and examples, security review, cross-platform CI, packaging, release process, contribution guidelines, compatibility policy |

## v1.0 deliverables

- **Adapter conformance tests:**
  `crates/veyqo-models/tests/conformance.rs` and
  `crates/veyqo-agents/tests/conformance.rs` check every provider and adapter
  against the same contract.
- **Documentation and examples:** README, installation, architecture,
  configuration, model providers, agent adapters, remote access, security
  review, troubleshooting, compatibility, release process, and example
  projects in `examples/`.
- **Security review:** `docs/security-review.md` with fixes and residual
  risks.
- **Cross-platform CI:** `.github/workflows/ci.yml` runs format, lint, and
  tests on Linux, macOS, and Windows.
- **Packaging and release:** `.github/workflows/release.yml` and
  `docs/release.md`.
- **Contribution guidelines:** `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, and
  issue and pull request templates.
- **Compatibility policy:** `docs/compatibility.md` and `CHANGELOG.md`.

## After v1.0

These items are from later drafts or optional deployments. They are not part
of the v1.0 scope above.

1. Write/edit tools and Git write tools with approval gates.
2. Isolated Git worktrees per concurrent task and integration steps to merge
   results safely.
3. OS-level sandboxing for command agents and MCP servers, plus reliable secret
   redaction in logs and events.
4. Performance measurements on low-end hardware (idle memory and CPU, event
   throughput, startup, and recovery time).
5. Optional hosted HTTPS deployment with multi-user roles. The current server
   is single-owner and local-first.
   