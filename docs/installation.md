# Installation guide

## Requirements

- Linux, macOS, or Windows. Linux and macOS are the primary targets.
- Rust stable toolchain (edition 2024). The pinned toolchain in
  `rust-toolchain.toml` is installed automatically by `rustup`.
- Git, to clone the source.
- A terminal for the CLI and TUI. A browser for the web dashboard.
- No GPU, Docker, or local model is required. Hosted model APIs are optional;
  the fake agent works offline.

## Build from source

```bash
git clone https://github.com/Joy-Majumder/VEYQO.git
cd VEYQO
cargo build --release
```

The binary is at `target/release/veyqo` (`target\release\veyqo.exe` on
Windows). Put it on your `PATH`, or copy it to a folder on `PATH`.

To install with Cargo:

```bash
cargo install --path crates/veyqo-cli --locked
```

The installed command is `veyqo`.

## Release archives

Each tagged release provides archives for Linux x86_64, macOS Apple Silicon,
and Windows x86_64. Download the asset for your system, extract it, and put
the `veyqo` binary on `PATH`.

Linux and macOS:

```bash
tar -xzf veyqo-linux-x86_64.tar.gz
mkdir -p ~/.local/bin
mv veyqo ~/.local/bin/veyqo
export PATH="$HOME/.local/bin:$PATH"
```

Check the install:

```bash
veyqo --version
```

Intel Mac users should build from source.

## First project

```bash
mkdir my-project && cd my-project
veyqo init
# Edit veyqo.toml: add employees, adapters, verification commands.
veyqo config check
veyqo doctor
veyqo run "Build a small TODO CLI in Rust"
veyqo report
```

Run state is stored in `.veyqo/veyqo.db` in the project folder.

## Use a real AI API

Set a key in your environment and select a provider in `veyqo.toml`:

```bash
export OPENAI_API_KEY="..."
veyqo model list
veyqo model test
```

Or install a coding-agent CLI (`codex`, `opencode`, `claude`, `gemini`,
`freebuff`) and set an employee `agent` to that preset. `veyqo doctor` checks
that the program is on `PATH`. Read
[model-providers.md](model-providers.md) and
[agent-adapters.md](agent-adapters.md).

## Web dashboard

```bash
veyqo server start
```

Open the printed URL, sign in with the access token, and press Ctrl+C to stop.
The dashboard is a PWA: use your browser's install or "Add to Home Screen"
option on desktop or phone. For phone access, read
[remote-access.md](remote-access.md).

## Terminal dashboard

```bash
veyqo tui
```

It needs an interactive terminal of at least 72 × 20 characters and a Unicode
capable terminal. Press `q` to quit and restore the terminal.

## Verify the build (contributors)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --check apps/web/app.js apps/web/sw.js
```

Read [CONTRIBUTING.md](../CONTRIBUTING.md) before you open a pull request.
