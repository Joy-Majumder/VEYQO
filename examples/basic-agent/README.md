# Basic agent example

Copy `veyqo.toml` into a project folder and run:

```bash
veyqo doctor
veyqo run "Build a small TODO CLI in Rust"
veyqo report
```

The starter config uses the fake agent, so it works offline. To use a real AI
API, set a model provider for the Boss or replace `agent` with a preset such
as `codex`, `opencode`, or `claude`. See
[docs/model-providers.md](../../docs/model-providers.md) and
[docs/agent-adapters.md](../../docs/agent-adapters.md).
