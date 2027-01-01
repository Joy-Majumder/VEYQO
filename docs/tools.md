# Workspace tools and context

Model-backed employees can inspect the workspace through a small set of
controlled tools. VEYQO also adds short excerpts from relevant files to the
task prompt. This helps a model answer questions about an existing project
without sending the whole repository.

Tools are **off by default**. Command agents such as `codex` or `opencode`
already have their own tools and are not affected.

## Configuration

```toml
[tools]
enabled = true
allowed = ["read_file", "list_files", "search_files", "git_*"]
max_steps = 8
context_files = 5

[tools.mcp.docs]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "./docs"]
```

| Field | Default | Meaning |
| --- | --- | --- |
| `enabled` | `false` | Turn on tools and context for model-backed employees |
| `allowed` | `[]` | Exact tool names or prefix patterns. Empty means all registered tools. `*` matches every tool; `git_*` matches Git tools; `mcp__docs__*` matches one MCP server |
| `max_steps` | `8` | Model/tool steps for one task, 1 to 32 |
| `context_files` | `5` | Workspace files added to the task context, 0 to 20. Zero turns context off |
| `mcp` | empty | MCP servers, keyed by server name |

Each MCP server entry has:

| Field | Default | Meaning |
| --- | --- | --- |
| `command` | required | Program on `PATH`, or a path with a folder separator |
| `args` | `[]` | Arguments passed to the program |
| `enabled` | `true` | Set to `false` to keep the entry but skip the server |

`veyqo doctor` reports tool status and checks that each enabled MCP server
program is on `PATH`.

## Built-in tools

All built-in tools are **read-only** and stay inside the task workspace.
They reject absolute paths, `..`, and symlinks that point outside the
workspace.

| Tool | Arguments | Result |
| --- | --- | --- |
| `read_file` | `path`, optional `start_line`, `end_line` | Numbered UTF-8 lines. At most 200 lines and 1 MiB per call |
| `list_files` | optional `path`, `max_entries` | Files and folders. Folders end with `/`. Skips `.git`, `.veyqo`, `node_modules`, and `target` |
| `search_files` | `query`, optional `path`, `max_matches` | Case-insensitive literal search with `path:line: text` results |
| `git_status` | none | `git status --short --branch` |
| `git_diff` | optional `staged`, `path` | Unstaged or staged diff |
| `git_log` | optional `limit` (default 10, max 50) | `git log --oneline` |

Tool results are cut at 12,000 characters. Files over the size limit are
skipped by search and context selection.

## How a model calls a tool

When tools are on, the system prompt lists each available tool with its JSON
parameter schema. The model calls one tool by replying with one JSON object:

```json
{"tool": "read_file", "arguments": {"path": "src/lib.rs", "start_line": 1, "end_line": 40}}
```

VEYQO runs the tool, adds the result to the conversation, and calls the model
again. This repeats until the model replies with plain text (the final answer)
or `max_steps` runs out. A task that reaches `max_steps` without a final
answer fails.

Tool activity appears in run events as output lines:

```text
[tool] read_file {"path":"src/lib.rs"}
[tool result] src/lib.rs: lines 1-40 of 120
```

If the model names an unknown tool or sends bad arguments, the tool error is
sent back to the model as the tool result. The model can correct itself on the
next step.

## Targeted context assembly

With `context_files` above zero, VEYQO scans the workspace for small text
files (up to 64 KiB) and scores them by task keywords. It adds the top files
as short excerpts under a 6,000 character budget. The scan skips `.git`,
`.veyqo`, `node_modules`, and `target`, binary files, and symlinks.

The task prompt still contains the objective, task title, description,
acceptance criteria, and workspace path. The context section is extra.

## MCP servers

MCP servers add their tools to the same registry. A tool from server `docs`
with tool name `search` is exposed as `mcp__docs__search`.

The bridge uses the MCP stdio transport: newline-delimited JSON-RPC 2.0 over
standard input and output. For tool discovery and each tool call, VEYQO
starts the server in the workspace folder, sends `initialize`, sends
`notifications/initialized`, then calls `tools/list` or `tools/call`. Each
request has a 30 second timeout, and the process is stopped afterwards.
Standard error from the server is discarded.

- If an enabled MCP server fails to start or sends invalid JSON, the task
  fails with a `tool setup failed` message.
- An MCP result with `isError: true` becomes a tool error for the model.
- MCP servers are external programs. They can perform side effects, and they
  run with your user permissions. Use trusted servers and limit them with
  `allowed`.
- API keys stay in the host environment. Put key names, not values, in
  `veyqo.toml`; the MCP process inherits the host environment.

## Security notes

- Tools are a controlled read interface, not a sandbox. The model can request
  any allowlisted tool, and verification commands still decide task success.
- Built-in filesystem and Git tools cannot change files.
- MCP tools can change files or call remote services if the server allows it.
  Use `allowed` and `[tools.mcp.<name>] enabled = false` to restrict them.
- Tool results and the model reply become run events. Do not enable tools in
  a workspace whose files must not be sent to the configured model provider.
- Model-backed employees send the selected context excerpts to the model
  provider. Turn `context_files` to zero if you do not want file excerpts in
  the prompt.
