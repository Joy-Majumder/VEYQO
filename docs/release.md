# Release process

This document explains how to cut and publish a VEYQO release. Read
[compatibility.md](compatibility.md) before a version change.

## Versioning

The workspace version lives in the root `Cargo.toml` under
`[workspace.package]`. Every crate uses `version.workspace = true`, so one
change updates all crates and `veyqo --version`.

- Releases use Git tags named `vMAJOR.MINOR.PATCH`, for example `v0.1.0`.
- While the project is pre-1.0, minor bumps may include config or interface
  changes. Document them in `CHANGELOG.md` and `PROGRESS.md`.
- Never move a published tag. If a release has a problem, publish a new patch
  version.

## Pre-release checklist

Run these from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --check apps/web/app.js apps/web/sw.js
```

Then do a small manual smoke test with the release binary:

```bash
cargo build --release
mkdir -p /tmp/veyqo-release-check && cd /tmp/veyqo-release-check
/path/to/VEYQO/target/release/veyqo init
/path/to/VEYQO/target/release/veyqo config check
/path/to/VEYQO/target/release/veyqo doctor
/path/to/VEYQO/target/release/veyqo run "Build a small TODO CLI in Rust"
/path/to/VEYQO/target/release/veyqo report
```

Check the web dashboard when server code or the web client changed:
`veyqo server start`, sign in, open the Setup dialog, start one fake run,
then `veyqo server stop`.

Before the tag:

1. Update the version in `Cargo.toml` and `Cargo.lock` (`cargo check` updates
   the lock file).
2. Move the `CHANGELOG.md` entries from "Unreleased" under the new version
   with the release date.
3. Add the work to `PROGRESS.md`.
4. Confirm README, `config/default.toml`, and docs match the code.
5. If the API, sign-in, or approval paths changed, recheck
   [security-review.md](security-review.md).

## Publish

```bash
git add -A
git commit -m "release: v0.1.0"
git tag -a v0.1.0 -m "VEYQO v0.1.0"
git push origin main
git push origin v0.1.0
```

The tag starts `.github/workflows/release.yml`. It runs the tests, builds the
release binary, and attaches these assets to the GitHub release:

| Asset | Platform |
| --- | --- |
| `veyqo-linux-x86_64.tar.gz` | Linux x86_64 |
| `veyqo-macos-aarch64.tar.gz` | macOS Apple Silicon |
| `veyqo-windows-x86_64.zip` | Windows x86_64 |

Each archive contains the `veyqo` binary, `README.md`, and `LICENSE`. The web
dashboard files are embedded in the binary, so there are no extra runtime
files. The release also gets generated notes from commits. Edit the release
text to match `CHANGELOG.md` if needed.

The macOS asset is built for Apple Silicon. Intel Mac users can build from
source with `cargo build --release` or `cargo install --path crates/veyqo-cli
--locked`.

## Local packaging

To build an archive by hand:

```bash
cargo build --release
mkdir -p dist
cp target/release/veyqo dist/veyqo
cp README.md LICENSE dist/
tar -czf veyqo-local.tar.gz -C dist .
```

On Windows, use `target\release\veyqo.exe` and `Compress-Archive` or a ZIP
tool.

## After publishing

- Check that the release page has all three assets and the download links
  work.
- Run `veyqo --version` from a downloaded archive on a clean folder.
- Do not edit a release asset in place. Publish a new patch release.

## Rollback

If a release is broken:

1. Mark the GitHub release as a pre-release or remove the release.
2. Do not delete or move the tag if other users may have pulled it.
3. Fix the problem, bump the patch version, and publish a new tag.
