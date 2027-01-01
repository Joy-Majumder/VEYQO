# Troubleshooting

## `no config file at ...`

Run `veyqo init` in your project folder, or pass `--config <path>`. The file
must be valid TOML. `veyqo config check` prints the exact parse or validation
error.

## Config errors

- **Unknown field or section:** VEYQO rejects typos on purpose. Compare the
  name with [configuration.md](configuration.md).
- **`boss.model is required`:** set `model` whenever `boss.provider` is set.
- **`boss.provider ... is not a known provider`:** use a built-in kind or add
  a matching `[providers.<name>]` table.
- **`max_concurrent_agents must not exceed max_employees`:** lower the
  concurrency or raise the employee limit.
- **`enabled employees exceed workforce.max_employees`:** disable an employee
  or raise the limit.

## `veyqo doctor` failures

- **Adapter `x`: program not found on PATH:** install the CLI, put it on
  `PATH`, or set `adapters.x.command` to the full path. On Windows, check
  `.exe`.
- **Model provider error:** read the message. It names the missing environment
  variable or the rejected `base_url`.
- **API key not set:** export one of the listed environment variables in the
  same shell where you run `veyqo`.

`veyqo doctor` exits with code 1 when a check fails. Warnings do not fail the
command.

## `veyqo model test` fails

- `401` or `403`: the key is wrong or does not have access to that model. Check
  the provider console.
- `404`: the model name or base URL is wrong. For OpenAI-compatible endpoints,
  `base_url` usually ends in `/v1`.
- `model provider ... needs one of these environment variables`: export the
  named key, or set `api_key_env` to the variable you use.
- Connection refused: for Ollama, check that the local server is running on
  port 11434.
- For Gemini, the default base URL is
  `https://generativelanguage.googleapis.com`. Do not add the model path to
  `base_url`.
- For Anthropic, the default base URL is `https://api.anthropic.com`.

## Agents fail or time out

- The last output lines are stored as events. Run `veyqo logs <RUN_ID>` or
  open the Tasks tab in the dashboard.
- A non-zero exit code fails the attempt. The engine retries according to
  `resources.max_retries_per_task`.
- `did not exit normally (timeout or cancellation)` means the task timeout
  (`resources.task_timeout_seconds`) expired, or the run was cancelled.
- Check that the agent CLI can run the same task by hand in the workspace
  folder. VEYQO does not pass provider keys to command agents; the CLI uses
  its own login or keys.

## Verification fails

`[verification] commands` run in the workspace after an agent succeeds. A
non-zero exit fails the task. Run the same command by hand in the workspace
to see the full output. The stored evidence line has the command, exit code,
and a short output tail.

## A run waits for approval

A task with `requires_approval` waits for a decision. A task can be gated by
the Boss plan, by `veyqo task create --requires-approval`, or by the keyword
policy in `[security]`. Approve with `veyqo approve <TASK_ID>`, reject with
`veyqo reject <TASK_ID>`, or use the dashboard.

A run in `waiting_for_approval` cannot be paused or resumed until you decide
the task.

## A run is paused and does nothing

`veyqo pause <RUN_ID>` stops the run at the next loop check. Continue it with
`veyqo runs resume <RUN_ID>`.

## Web dashboard

- **Server refuses to start:** a non-loopback bind needs `[server]
  remote_access` set to `local`, `private`, or `hosted`. For local use, bind
  `127.0.0.1`.
- **`a VEYQO server is already running`:** use `veyqo server status`, then
  `veyqo server stop`, or open the printed URL.
- **Sign-in fails:** use the token printed at start, or the value of
  `VEYQO_SERVER_TOKEN`. It is not shown again after start. Five wrong tries
  lock sign-in for 30 seconds.
- **Phone cannot connect:** check the bind address, network, VPN, and host
  firewall. Read [remote-access.md](remote-access.md).
- **Dashboard shows old files after an update:** reload the page. The service
  worker loads the app shell from the network first and the API always from
  the network.
- **`veyqo server stop` not supported on Windows:** press Ctrl+C in the
  server terminal.

## Terminal dashboard

`veyqo tui` needs an interactive terminal of at least 72 × 20 characters. On
a pipe or with `TERM=dumb`, use `veyqo status`, `veyqo runs list`, and
`veyqo report`. If the terminal looks wrong after an exit, run `reset` in
your shell.

## Database

The database is a normal SQLite file at `.veyqo/veyqo.db`. Back it up by
copying the file while no run is active. Run state survives a restart. A task
left in `running` by a dead process is failed on the next run and goes through
retry rules. Use `veyqo runs resume <RUN_ID>` to continue an unfinished run.

## Still stuck

Open a bug report with the VEYQO version (`veyqo --version`), your OS, the
exact command, and the error text. Never paste API keys, server tokens, or
private repository content.
