# Model providers

VEYQO uses model APIs in two places:

- The **Boss planner** turns an objective into a task plan.
- A **model-backed employee** completes tasks directly through a model API.

Agent command adapters (`codex`, `opencode`, `claude`, `gemini`, `freebuff`,
or custom commands) are separate. They run their own agent loop.

API keys stay on your machine in environment variables. They are never read
from `veyqo.toml` and never reach the browser.

## Configure the planner

Set a provider and model in `veyqo.toml`:

```toml
[boss]
provider = "openai"
model = "gpt-4o-mini"
```

Without a provider, the Boss uses a small deterministic plan. That is useful
for offline runs and fake agents.

Check the setup:

```bash
veyqo doctor          # shows the provider and whether its key is set
veyqo model list      # lists providers and key status
veyqo model test      # sends one short prompt to the planner model
```

`veyqo model test` accepts overrides:

```bash
veyqo model test --provider anthropic --model claude-sonnet-4
veyqo model test --provider openai-compatible --model my-model \
  --base-url http://localhost:8000/v1 --api-key-env MY_KEY
```

## Built-in providers

| Provider | Default base URL | API key environment variables |
| --- | --- | --- |
| `openai` | `https://api.openai.com/v1` | `VEYQO_OPENAI_API_KEY`, `OPENAI_API_KEY` |
| `openrouter` | `https://openrouter.ai/api/v1` | `VEYQO_OPENROUTER_API_KEY`, `OPENROUTER_API_KEY` |
| `anthropic` | `https://api.anthropic.com` | `VEYQO_ANTHROPIC_API_KEY`, `ANTHROPIC_API_KEY` |
| `gemini` | `https://generativelanguage.googleapis.com` | `VEYQO_GEMINI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` |
| `ollama` | `http://localhost:11434/v1` | none (optional) |
| `openai-compatible` | needs `base_url` | `VEYQO_MODEL_API_KEY` (optional) |
| `fake` | none | none (offline test provider) |

Set the key before you start VEYQO:

```bash
export ANTHROPIC_API_KEY="..."
veyqo run "Build a small TODO CLI in Rust"
```

Anthropic uses the Messages API. Gemini uses `generateContent`. All other
providers use the OpenAI chat completions shape.

## Add any other AI API

Use a `[providers.<name>]` table for an API that is not built in. Most APIs
expose an OpenAI-compatible endpoint:

```toml
[boss]
provider = "deepseek"
model = "deepseek-chat"

[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "DEEPSEEK_API_KEY"
```

- `kind` is `openai-compatible`, `openai`, `openrouter`, `anthropic`, `gemini`,
  or `ollama`.
- `base_url` is required for `openai-compatible`. It is optional for other
  kinds and overrides the default.
- `api_key_env` names the environment variable that holds the key. If you omit
  it, the built-in environment variables for the kind are used.
- A named provider can override a built-in name.

You can also set `boss.api_key_env` to choose a different environment variable
for the planner without defining a provider table:

```toml
[boss]
provider = "openai"
model = "gpt-4o-mini"
base_url = "https://my-proxy.example.com/v1"
api_key_env = "MY_PROXY_KEY"
```

## Model-backed employees

An employee can work through a model API instead of an agent CLI. Two ways:

Use the configured planner model:

```toml
[[employees]]
id = "researcher"
role = "researcher"
agent = "model"
```

Or give an employee its own provider and model:

```toml
[[employees]]
id = "writer"
role = "writer"
agent = "writer"

[adapters.writer]
provider = "anthropic"
model = "claude-sonnet-4"
# base_url = "..."       # optional
# api_key_env = "..."    # optional
```

The harness still runs `[verification]` commands after the task. A model agent
has no tools and no file access. It only returns text. For work that must edit
files or run commands, use a coding-agent adapter (`codex`, `opencode`, and so
on) or add a custom command adapter.

## Dashboard setup view

Open **Setup** in the web dashboard to see:

- planner mode, provider, model, and readiness;
- configured and built-in providers with API key status (names only);
- adapters in use by the team;
- verification commands.

**Test model** sends one short prompt through the configured planner provider
and shows the reply or the error. The same check is available with
`veyqo model test`.
