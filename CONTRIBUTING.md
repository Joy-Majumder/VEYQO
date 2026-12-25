# Contributing to VEYQO

This document defines the rules for all contributions. Read it fully before you
open an issue or a pull request. Contributions that do not follow these rules
may be closed without review.

VEYQO is in early development. Core types, crate boundaries, and adapter
interfaces can change without notice until v1.0.

## 1. Ground rules

1. **Ask first for large changes.** Open an issue and wait for maintainer
   approval before you write code for a new crate, a new adapter, a new
   dependency, or any change that touches security, storage, or the scheduler.
2. **One pull request, one purpose.** Do not mix refactors, formatting, and
   features in one pull request.
3. **No silent behavior changes.** If your change alters CLI output, config
   format, API routes, or database schema, document it in the same pull request.
4. **No unverified claims.** Do not mark a feature as done until it is built,
   tested, and documented.
5. **No scope creep.** Do not add features that are not in the approved issue.

## 2. What is not accepted

- Secrets, API keys, tokens, or personal data in code, tests, config, logs, or
  commit history.
- Unwrap or panic calls on runtime values that can fail. Use typed errors.
- New dependencies without a clear reason in the pull request description.
  Every dependency is reviewed for license, maintenance, and weight.
- Changes to the security model, approval rules, or permissions without a
  maintainer-approved issue.
- Disabled tests, skipped checks, or weakened assertions.
- Generated files, build output, or editor files in a commit.
- Code or comments generated without understanding, review, or tests.

## 3. Development setup

Requirements:

- Rust stable toolchain (edition 2024). The pinned toolchain in
  `rust-toolchain.toml` is used automatically.
- Git.

Before you start:

```bash
git clone <repo-url>
cd veyqo
cargo build
```

## 4. Quality gates

Every pull request must pass all of these locally before you request review:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Rules:

- A pull request with failing CI will not be reviewed.
- New logic needs unit tests. Every bug fix needs a test that fails before the
  fix and passes after it.
- Integration tests that touch SQLite or processes belong in
  `tests/integration/`.
- Do not ignore warnings. Fix them.

## 5. Code rules

- Use Rust 2024 edition. Keep crates small and focused on one responsibility.
- Do not create new crates without maintainer approval. Start in the closest
  existing crate.
- Public items need doc comments that explain purpose and failure cases.
- Return typed errors. Use `anyhow` only at application boundaries.
- Never print, log, or store secrets. Credentials come from environment
  variables or an OS credential store only.
- Keep logs structured with `tracing`. Never include secrets or full prompts
  with credentials in logs.
- All timestamps are UTC.
- Follow the repository layout in `README.md`. Do not add new top-level
  folders without approval.
- Use `assets/logo/` as the only source for logo and icon files.

## 6. Documentation

- Write in plain English. Short sentences, active voice, one idea per sentence.
- Update `README.md` when user-facing behavior changes.
- Update `PROGRESS.md` when you complete a milestone step.
- Keep `draft.md` as the blueprint. Do not edit it for implementation details.
- Documentation must match the code. Wrong docs are treated as a bug.

## 7. Commit rules

- Use clear commit messages: `<area>: <what changed and why>`.
  Example: `core: add TaskStatus state machine`.
- Keep commits small and buildable. Each commit should pass `cargo test`.
- Do not commit `target/`, `.env`, drafts, or local machine files.
- Do not rewrite history on shared branches. Do not force-push main.

## 8. Pull request process

Your pull request description must include:

1. What changed.
2. Why it is needed, with a link to the issue.
3. How it was tested, with the exact commands you ran.
4. Open risks and anything not covered by tests.
5. Screenshots or a short description for UI changes.

Review rules:

- At least one maintainer approval is required.
- All review comments must be resolved before merge.
- The reviewer may request changes for style, safety, tests, or scope.
- Merge method: squash merge, one commit per pull request.

## 9. Security reports

Do not report security problems in public issues or pull requests. Follow
`SECURITY.md`.

## 10. Code of conduct

All participants must follow `CODE_OF_CONDUCT.md`. Violations are reported
privately to the maintainer. Severe violations lead to a ban.

## 11. License

By contributing, you agree that your contributions are licensed under the
Apache License 2.0 (`LICENSE`). You confirm that you wrote the code or have the
right to submit it.
