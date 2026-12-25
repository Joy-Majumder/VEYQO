# Security Policy

VEYQO runs AI agents that can execute commands and change files on your machine.
Security is a core requirement, not an add-on. This document defines how to
report problems and the security rules the project follows.

## 1. Reporting a vulnerability

**Never report a security problem in a public issue, discussion, or pull
request.**

Send a private report to: **gopalmajumdarjoy@gmail.com**

Use the subject line `VEYQO SECURITY REPORT`. Include:

- A short description of the problem and its impact.
- Steps to reproduce it.
- The affected version, commit hash, or branch.
- A proof of concept, if it is safe to share.
- Any suggested fix or mitigation.

Rules:

- Do not open a public issue until the fix is released or the maintainer agrees
  to disclosure.
- Do not test against systems, accounts, or data you do not own.
- Do not access, change, or delete data that is not yours.
- Do not share details with others before the fix is released.

## 2. Response targets

These are targets, not legal guarantees:

| Step | Target time |
| --- | --- |
| Acknowledge the report | 72 hours |
| Triage and confirm severity | 7 days |
| Fix for critical issues | 14 days |
| Public disclosure | After a fix is released, in agreement with the reporter |

The maintainer will tell you the status of your report. If you get no reply in
72 hours, send a follow-up email.

## 3. Severity guide

- **Critical:** remote code execution, unauthorized remote control, secret
  leakage, policy bypass, or escape from workspace limits.
- **High:** agent permission bypass, approval bypass, data loss, or denial of
  service on the host.
- **Medium:** information leakage, weak defaults, or issues that need user
  interaction.
- **Low:** hardening issues with little or no practical impact.

## 4. In scope

- Agent process execution and cancellation.
- Workspace and file permission limits.
- The policy engine and approval flow.
- Credential handling, redaction, and storage.
- The HTTP API, authentication, and session handling.
- WebSocket / SSE event streams.
- Prompt injection from repository files, web pages, or tool output.
- The web dashboard and PWA.
- Database content and migrations.

## 5. Out of scope

- Problems in third-party agent CLIs or model providers that VEYQO only launches.
  Report those to the vendor.
- Attacks that need an already compromised host or admin account.
- Missing hardening features that are already listed as planned and unimplemented
  in the roadmap. Report those as a normal issue.
- Social engineering or physical access.

## 6. Security rules for the codebase

All code must follow these rules:

1. **The harness enforces policy, not the agent prompt.** Permissions, limits,
   and approvals are checked in code. A prompt never grants access.
2. **Untrusted input.** Repository files, web pages, tool output, and
   agent-generated text are untrusted data. They can never change policies,
   permissions, or approval state.
3. **No hard-coded credentials.** No secrets in code, tests, config files, logs,
   reports, URLs, or error messages.
4. **Secrets stay on the host.** Provider keys are never sent to remote clients,
   phones, or the browser. Logs and reports redact secrets.
5. **Deny by default.** New permissions, network access, and exposure must be
   off by default and wait for approval.
6. **Loopback only by default.** The server binds to `127.0.0.1` until the owner
   enables network access. Public internet exposure needs explicit confirmation.
7. **Authentication is required** for every remote session. Tokens have expiry
   and can be revoked. Cookie sessions need CSRF protection. Validate origins.
8. **Rate limits** on authentication and sensitive endpoints.
9. **Audit everything important.** Approvals, permission changes, and control
   actions are recorded with who, what, when, policy applied, and outcome.
10. **A child process is not a sandbox.** Do not claim isolation until it is
    implemented and tested.
11. **Least privilege.** Use the smallest permission set needed for each task.
12. **Dependencies are reviewed.** New dependencies need approval for license,
    maintenance, and security history.

## 7. Planned security model

These controls are designed but not complete until built and tested:

- Owner approval for destructive commands, deployment, secret access, and
  changes outside the workspace.
- Workspace-only file access by default.
- Process isolation layers (working directory and allowlists, OS user limits,
  OS sandbox, optional containers, Wasmtime for compatible tools).
- Bounded concurrency, retry limits, timeouts, and budget limits to stop runaway
  work.
- Event log and recovery that survive a crash.

No control is advertised as complete before it is implemented and verified.

## 8. Security review of pull requests

Pull requests that touch security, storage, approvals, credentials, the API, or
process execution need a reviewer with security focus and explicit maintainer
approval. Tests are required for every security fix.

## 9. Supported versions

VEYQO is in early development. Only the latest commit on the main branch gets
security fixes. There are no supported release versions yet.

## 10. Safe harbor

The maintainer will not take action against researchers who follow this policy,
act in good faith, avoid harm to users and data, and give time to fix the issue
before disclosure.
