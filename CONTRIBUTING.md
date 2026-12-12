# Contributing to Unlost

Thanks for your interest in Unlost! Bug reports, ideas and pull requests are all welcome. For anything larger than a small fix, please open an issue first so we can agree on the approach before you put time into it.

## Getting started

You need Rust 1.94 or later and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. On Windows that means the Visual Studio C++ Build Tools; WebView2 is already part of Windows 10 and 11.

```sh
cargo test --workspace                       # run all tests
cargo run -p unlost-desktop                  # start the desktop app (debug build)
cargo run -p unlost-cli -- verify <SOURCE> <BACKUP>   # run the command-line tool
```

## Project layout

```
crates/unlost-core   Verification engine (library): scan, compare, hash, fingerprints, copy, reports
crates/unlost-cli    `unlost` command-line tool
desktop/             Tauri 2 desktop app: Rust commands in src/main.rs, plain HTML/CSS/JS UI in ui/
docs/                Website (unlost.dev): landing page, user guide, command-line reference, how it works
```

The UI has no Node.js build step: `desktop/ui` is embedded into the binary at compile time. The website is plain HTML and CSS; its screenshots in `docs/assets/` are of the real desktop UI, so please update them if you change what they show.

## Before you open a pull request

Run the same checks the CI runs:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
node desktop/tests/check-ui.mjs
```

The UI check opens a temporary copy of the page in headless Chrome with simulated Tauri commands. Set `CHROME_BIN` to use a different Chrome or Chromium executable. Building the app itself still requires no JavaScript tooling.

- Add or update tests for behaviour you change, especially in `unlost-core`.
- Keep the promise that originals are read-only: nothing may write to, rename or delete a file on the originals side.
- Write commit messages in the [Conventional Commits](https://www.conventionalcommits.org/) style, e.g. `fix(core): report unreadable folders`.

By contributing, you agree that your contribution is dual-licensed under MIT OR Apache-2.0, as described in the [README](README.md#-license).

## Releasing

*For maintainers.* The version lives in one place: `version` under `[workspace.package]` in the root `Cargo.toml`. The app, installers and CLI all take it from there.

1. Set the new version, e.g. `version = "0.2.0"`, and run `cargo check` so `Cargo.lock` picks it up. Commit both and push.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The **Release** workflow checks that the tag matches the version, builds the installers and command-line archives for every platform, and attaches them with a `SHA256SUMS.txt` to a **draft** release with generated notes.
4. Review the draft on GitHub's Releases page and publish it.

To try the builds without releasing anything, open **Actions → Release → Run workflow**. The installers then appear as downloadable artifacts on the run page for 7 days.

The installers are not code-signed, since that needs paid certificates. To sign them, add a Windows code-signing certificate, or an Apple Developer ID with notarization, following [Tauri's distribution guides](https://v2.tauri.app/distribute/).
