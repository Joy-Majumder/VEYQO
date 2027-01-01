# Configuration reference

VEYQO reads `veyqo.toml` from the current folder (use `--config <path>` for
another file). Run `veyqo config check` or `veyqo init` to validate or create
it. Unknown fields and unknown sections are rejected so typos do not pass
silently.

Secrets never go in this file. Keep API keys and server tokens in environment
variables.

## `[project]`

| Field | Default | Meaning |
| --- | --- | --- |
| `name` | `"veyqo-project"` | Project display name |
| `workspace` | `"./workspace"` | Agent working folder, relative to the config file folder |

The workspace is created on the first run. The database lives at
`<config folder>/.veyqo/veyqo.db`.

## `[boss]`

| Field | Default | Meaning |
| --- | --- | --- |
| `name` | `"boss"` | Boss display name |
| `agent` | `"fake"` | Boss agent adapter (preset or `[adapters.<name>]`) |
| `provider` | none | Model provider for planning: a built-in kind or a `[providers.<name>]` name. Without it, planning is deterministic |
| `model` | none | Model name. Required when `provider` is set |
| `base_url` | provider default | Optional API base URL override |
| `api_key_env` | provider default | Optional environment variable name for the key |

Built-in providers: `fake`, `openai`, `openrouter`, `anthropic`, `gemini`,
`ollama`, `openai-compatible`. See [model-providers.md](model-providers.md).

## `[workforce]`

| Field | Default | Range / rule |
| --- | --- | --- |
| `autonomous_delegation` | `true` | Planner hint |
| `max_employees` | `4` | 1 to 64; enabled employees must not exceed it |
| `max_concurrent_agents` | `1` | 1 to 32; must not exceed `max_employees` |
| `max_delegation_depth` | `3` | At most 10 |

Parallel execution is off by default. When
`resources.enable_parallel_execution = true`, up to
`workforce.max_concurrent_agents` tasks can run at the same time.

## `[[employees]]`

One table per employee.

| Field | Default | Meaning |
| --- | --- | --- |
| `id` | required | Unique employee ID |
| `role` | required | Role label, such as `developer` or `reviewer` |
| `agent` | required | Adapter preset, `[adapters.<name>]` name, or `model` |
| `capabilities` | `[role]` | Capabilities used for task matching; the role is always included |
| `enabled` | `true` | Disabled employees are not assigned tasks |

## `[adapters.<name>]`

Custom adapters. Use either a command or a model provider, not both.

Command agent:

| Field | Meaning |
| --- | --- |
| `command` | Program on `PATH`, or a path with a folder separator |
| `args` | Arguments; `{prompt}` and `{workspace}` are replaced. Prompt goes to stdin when no arg has `{prompt}` |

Model-backed employee:

| Field | Meaning |
| --- | --- |
| `provider` | Provider kind or `[providers.<name>]` name |
| `model` | Model name |
| `base_url` | Optional URL override |
| `api_key_env` | Optional key environment variable |

An `[adapters.<name>]` entry overrides a built-in preset with the same name.

## `[providers.<name>]`

Named model providers for APIs that are not built in.

```toml
[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "DEEPSEEK_API_KEY"
```

| Field | Rule |
| --- | --- |
| `kind` | `openai`, `openrouter`, `ollama`, `anthropic`, `gemini`, or `openai-compatible` |
| `base_url` | Required for `openai-compatible`; optional override for other kinds |
| `api_key_env` | Optional environment variable name for the key |

## `[security]`

These flags are boolean; all default to `true`.

| Field | Effect |
| --- | --- |
| `require_approval_for_destructive_commands` | Gate task text containing destructive keywords (`rm -rf`, `delete`, `drop table`, `wipe`, `destroy`, `git reset --hard`, `force push`) |
| `require_approval_for_deployment` | Gate task text containing deployment keywords (`deploy`, `production`, `publish package`, `release to`) |
| `require_approval_for_external_network_access` | Gate task text containing network keywords (`curl `, `wget `, `http://`, `https://`, `external network`, `send email`) |
| `restrict_workspace_access` | Policy default. Command agents always start in the workspace folder |
| `redact_secrets` | Policy default for secret handling. Do not rely on it as a sandbox |

The approval keywords are checked against the plan task title, description,
and acceptance criteria, and against the title and description of manual
tasks. The check is conservative. A plan or manual task can require approval
directly. Keyword checks are not a command sandbox; agents run as your OS user.

## `[tools]`

Controlled tools and context for model-backed employees. Off by default.
Read [tools.md](tools.md) for the tool list, the model call protocol, and MCP
setup.

| Field | Default | Rule / meaning |
| --- | --- | --- |
| `enabled` | `false` | Turn on tools and context for model-backed employees only |
| `allowed` | `[]` | Exact tool names or prefix patterns (`git_*`, `mcp__docs__*`, `*`). Empty means every registered tool |
| `max_steps` | `8` | 1 to 32 model/tool steps for one task |
| `context_files` | `5` | 0 to 20 files added to the task prompt. Zero turns context off |
| `mcp` | `{}` | MCP servers, keyed by server name |

Each `[tools.mcp.<name>]` table is an MCP server over stdio:

| Field | Default | Meaning |
| --- | --- | --- |
| `command` | required | Program on `PATH`, or a path with a folder separator |
| `args` | `[]` | Arguments passed to the program |
| `enabled` | `true` | Set to `false` to skip the server |

Built-in tools are read-only and limited to the task workspace. MCP servers
are external programs and are not sandboxed.

## `[resources]`

| Field | Default | Rule |
| --- | --- | --- |
| `max_retries_per_task` | `2` | Retries after a failed attempt |
| `task_timeout_seconds` | `1800` | 1 to 86400 seconds |
| `agent_idle_timeout_seconds` | `300` | 1 to 86400 and not above the task timeout |
| `enable_parallel_execution` | `false` | Allow bounded task concurrency |

## `[verification]`

| Field | Default | Meaning |
| --- | --- | --- |
| `commands` | `[]` | Shell commands run in the workspace after an agent succeeds. Non-zero exit fails the task |

Commands run through the system shell with the task timeout. Evidence lines
store the command, exit code, and a short output tail.

## `[server]`

| Field | Default | Meaning |
| --- | --- | --- |
| `enabled` | `false` | Recorded setting; the server still starts only with `veyqo server start` |
| `bind_address` | `"127.0.0.1"` | Listen address. Non-loopback binds need `remote_access` other than `disabled` |
| `port` | `7331` | 1 to 65535 |
| `remote_access` | `"disabled"` | `disabled`, `local`, `private`, or `hosted` |

Use `veyqo server start --bind ADDR --port N` to override for one run. Read
[remote-access.md](remote-access.md) for network setup.

## Environment variables

| Variable | Purpose |
| --- | --- |
| `VEYQO_SERVER_TOKEN` | Fixed server access token instead of a random one |
| `VEYQO_OPENAI_API_KEY`, `OPENAI_API_KEY` | OpenAI key |
| `VEYQO_OPENROUTER_API_KEY`, `OPENROUTER_API_KEY` | OpenRouter key |
| `VEYQO_ANTHROPIC_API_KEY`, `ANTHROPIC_API_KEY` | Anthropic key |
| `VEYQO_GEMINI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` | Gemini key |
| `VEYQO_MODEL_API_KEY` | Optional key for `openai-compatible` endpoints |
| Any name set in `api_key_env` | Key for a named provider, Boss override, or model adapter |
| `NO_COLOR`, `TERM=dumb` | Turn off CLI color and symbols |

## Full example

```toml
[project]
name = "my-project"
workspace = "./workspace"

[boss]
name = "boss"
agent = "fake"
provider = "deepseek"
model = "deepseek-chat"

[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "DEEPSEEK_API_KEY"

[workforce]
autonomous_delegation = true
max_employees = 4
max_concurrent_agents = 1
max_delegation_depth = 3

[[employees]]
id = "developer"
role = "developer"
agent = "model"
capabilities = ["developer", "rust"]
enabled = true

[adapters.writer]
provider = "anthropic"
model = "claude-sonnet-4"

[resources]
max_retries_per_task = 2
task_timeout_seconds = 1800
agent_idle_timeout_seconds = 300
enable_parallel_execution = false

[security]
restrict_workspace_access = true
redact_secrets = true
require_approval_for_destructive_commands = true
require_approval_for_deployment = true
require_approval_for_external_network_access = true

[verification]
commands = ["cargo test"]

[tools]
enabled = false
allowed = []
max_steps = 8
context_files = 5

[server]
enabled = false
bind_address = "127.0.0.1"
port = 7331
remote_access = "disabled"
```
