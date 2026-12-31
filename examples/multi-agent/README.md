# Multi-agent example

This project uses a Boss model provider and two model-backed employees
(`agent = "model"` and a custom `[adapters.writer]`). The shipped config uses
the fake provider so it runs offline:

```bash
veyqo doctor
veyqo model list
veyqo run "Plan and document a small task tracker"
veyqo report
```

To use a real AI API, copy this folder, set `[boss]` to a provider such as
`openai`, `anthropic`, or `gemini`, set the API key in your environment, and
run `veyqo model test` first. For a custom API, add a `[providers.<name>]`
table. See [docs/model-providers.md](../../docs/model-providers.md).

`agent = "model"` uses the Boss provider and model. The `writer` employee uses
its own provider and model from `[adapters.writer]`.
