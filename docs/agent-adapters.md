# Agent adapters

An adapter runs one task for an AI employee. VEYQO supports two kinds:

- **Command agents** run an external program, such as a coding agent CLI.
- **Model agents** call a model API directly and return text.

The harness starts the adapter, records its output and events, enforces the
timeout, and runs `[verification]` commands after it succeeds.

## Built-in presets

Set an employee's `agent` field to a preset name:

| Preset | What it runs |
| --- | --- |
| `fake` | Built-in fake agent for tests and offline runs |
| `opencode` | `opencode run "{prompt}"` |
| `codex` | `codex exec "{prompt}"` |
| `claude` | `claude -p "{prompt}"` |
| `gemini` | `gemini -p "{prompt}"` |
| `freebuff` | `freebuff --print --prompt "{prompt}"` |
| `model` | The `[boss]` model provider and model |

For command presets, the agent runs in the workspace folder. Its standard
output and error lines become events. The last standard output line is stored
as the agent claim. A non-zero exit code fails the attempt and uses the retry
and timeout rules from `[resources]`.

`veyqo doctor` checks that the program for each configured adapter is on
`PATH`.

## Custom command adapters

Use `[adapters.<name>]` for any other agent CLI:

```toml
[adapters.my-agent]
command = "my-agent"
args = ["run", "{prompt}"]
```

- `command` is looked up on `PATH`, or used as a path when it contains a folder
  separator.
- `{prompt}` is replaced with the full task prompt.
- `{workspace}` is replaced with the workspace path.
- If no argument contains `{prompt}`, the prompt is written to standard input
  followed by a newline. Standard input is closed after that.
- The adapter runs in the workspace directory. The workspace is created on the
  first run.
- A custom entry wins over a preset with the same name.

The task prompt includes the run objective, the task title and description,
and the acceptance criteria. VEYQO does not pass provider API keys to command
agents. The agent CLI uses its own credentials.

## Model-backed adapters

Use `provider` and `model` instead of `command` to call a model API:

```toml
[adapters.writer]
provider = "openai"
model = "gpt-4o-mini"
# base_url = "..."       # optional override
# api_key_env = "..."    # optional environment variable name
```

Provider kinds and key variables are described in
[model-providers.md](model-providers.md). A model agent:

- sends the task prompt to the provider with a short system instruction;
- emits the reply as standard output lines, up to 500 lines;
- fails the task on a provider error, timeout, or stop request;
- has no tools by default and does not read or write files.

With `[tools] enabled = true`, a model agent also gets selected workspace
context and can use allowlisted read-only filesystem and Git tools plus MCP
server tools. It calls one tool per model reply until it returns a final
answer or reaches `tools.max_steps`. Command agents are not affected. Read
[tools.md](tools.md) for the tool list and setup.

Use a model agent for research, writing, review, or planning tasks. Use a
command agent when the task must change files or run commands.

## Adapter contracts

Every adapter implements the same interface:

- `AgentAdapter::name` returns the adapter name.
- `AgentAdapter::start` creates a session and returns an event stream with a
  control handle.

The event stream sends `Started`, zero or more `Output` lines, and one
`Finished` event. `Finished.success` is true only when the task work itself
succeeded. The harness never trusts agent output as proof. It stores the claim
and the observed exit state separately, and verification commands decide
success when configured.

## Capabilities

Each employee has capabilities. The default capability is the role. To limit
or extend it, set `capabilities`:

```toml
[[employees]]
id = "reviewer"
role = "reviewer"
agent = "reviewer"
capabilities = ["reviewer", "rust"]
```

The Boss planner only assigns a task to an employee whose capabilities include
all `required_capabilities`. `veyqo doctor` reports a missing program or
missing model key for each adapter in use.
