<p align="center">
  <img src="desktop/icons/icon.svg" width="112" height="112" alt="Unlost logo">
</p>

<h1 align="center">Unlost</h1>

<p align="center">
  <strong>Know your backup is complete and undamaged before you format the card.</strong>
</p>

<p align="center">
  <a href="https://github.com/B-X-Y/unlost/actions/workflows/ci.yml"><img src="https://github.com/B-X-Y/unlost/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/B-X-Y/unlost/actions/workflows/audit.yml"><img src="https://github.com/B-X-Y/unlost/actions/workflows/audit.yml/badge.svg?branch=main" alt="Security audit"></a>
  <br>
  <img src="https://img.shields.io/badge/Rust-1.94%2B-dea584?logo=rust&amp;logoColor=white" alt="Rust 1.94+">
  <a href="https://v2.tauri.app/"><img src="https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&amp;logoColor=white" alt="Tauri 2"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-5c7cfa" alt="Platforms: Windows, macOS, Linux">
  <img src="https://img.shields.io/badge/originals-read--only-2f9e44" alt="Originals: read-only">
</p>

<p align="center">
  <a href="#-what-it-does">Features</a> ·
  <a href="#-building">Building</a> ·
  <a href="#-command-line">Command line</a> ·
  <a href="#-releasing">Releasing</a>
</p>

Unlost checks that a backup is a **complete, undamaged copy** of your originals, for example a photographer's memory card copied to one or more drives. It lists what is missing, truncated or silently corrupted, so you know before you format the card.

It ships as a 🖥️ desktop app (Tauri, Rust backend) and a ⌨️ command-line tool (`unlost`). Both use the same Rust engine, `unlost-core`.

## 🔒 Your originals are read-only

- Original files are only ever opened for reading. Unlost never renames, moves, changes or deletes them.
- Unlost refuses to save a report or fingerprint inside the originals folder. If a backup folder sits inside the originals, that folder is skipped when listing the originals, and copying into it is refused.
- Copying missing files is optional and writes only into the backup. Existing files are never overwritten. Each copy goes to a temporary `*.unlost-partial` file, is flushed to disk, read back and compared with the original by hash, and only then renamed into place.

## ✨ What it does

| | |
|---|---|
| ⚡ **Quick check** (names + sizes) | Takes seconds and reads no file contents. Finds missing and truncated files. |
| 🔬 **Full check** (content hash) | Reads every file on both sides and compares hashes. Also catches files that are damaged but still the right size. Choose **BLAKE3** (fastest) or **SHA-256** (most compatible). |
| 💽 **Several backups at once** | Check the card against two or three drives in one run. In a full check each original is read only once. |
| 🧾 **Fingerprints** | Save every file's name, size and hash to a small `.unlost.json` file. You can verify against it later without the originals: after the card is formatted, at another location, or years later to catch bit rot. |
| 📥 **Copy missing files** | Fill the gaps in a backup with hash-checked copies. |
| 📊 **Reports** | Export CSV (for spreadsheets) or the full JSON report. |
| 🧹 **Sensible matching** | System junk (`.DS_Store`, `Thumbs.db`, `._*`, `$RECYCLE.BIN`…) is skipped by default. Mac and Windows spellings of accented names are treated as equal. Name matching can ignore upper/lower case. You can limit a check to certain file types, e.g. RAW + JPEG only. |
| 🩺 **Failing drives** | Files and folders that cannot be read are reported as *Unreadable*, not silently skipped. |
| 🎛️ **Comfort** | Progress with speed and time left, cancel at any time, drag and drop folders, settings remembered, light and dark theme. |

### 🚦 What each result means

| Status | Meaning |
|---|---|
| ✅ OK | Present; identical in a full check, same size in a quick check |
| ❌ Missing | In the originals, not in the backup |
| 💥 Corrupted | Same name and size, different contents (full check only) |
| 📏 Size differs | Usually an interrupted copy |
| ⚠️ Unreadable | Could not be read on one side, so it could not be checked |
| ➕ Only in backup | Extra file in the backup. Not counted as a problem |

## 📁 Project layout

```
crates/unlost-core   Verification engine (library): scan, compare, hash, fingerprints, copy, reports
crates/unlost-cli    `unlost` command-line tool
desktop/             Tauri 2 desktop app: Rust commands in src/main.rs, plain HTML/CSS/JS UI in ui/
docs/                Website: landing page, user guide, command-line reference, how it works
```

The UI has no Node.js build step. `desktop/ui` is embedded into the binary at compile time.

## 🌐 Website

The website in `docs/` is published by GitHub Pages (**Settings → Pages**: branch `main`, folder `/docs`). It is plain HTML and CSS with two Jekyll touches that GitHub Pages runs for you:

- The header and footer are shared from `docs/_includes/`.
- Links to this repository come from the repository's metadata (`site.github.repository_url`, `site.github.releases_url`). Links between pages are relative.

As a result, no address is written into the site: it keeps working if it moves to another domain or the repository is renamed. The screenshots in `docs/assets/` are of the real desktop UI.

## 🔨 Building

Requirements: a recent stable Rust toolchain and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. On Windows that means the Visual Studio C++ Build Tools; WebView2 is already part of Windows 10 and 11.

```powershell
cargo test --workspace                      # run all tests
cargo run -p unlost-desktop                 # start the desktop app (debug build)
cargo build --release -p unlost-desktop     # target/release/unlost-desktop.exe
cargo build --release -p unlost-cli         # target/release/unlost.exe
```

To build installers (MSI/NSIS on Windows, DMG on macOS, AppImage/deb on Linux), install the Tauri CLI and run it from `desktop/`:

```powershell
cargo install tauri-cli --version "^2"
cd desktop; cargo tauri build
```

## 🤖 Continuous integration

GitHub Actions workflows live in `.github/workflows/`:

| Workflow | When | What |
|---|---|---|
| `ci.yml` | Every push to `main` and every pull request | `cargo fmt --check`; a syntax check of the UI scripts and Tauri config; Clippy with warnings as errors and all tests on Linux and Windows; rustdoc with warnings as errors; a build with the minimum Rust version from `Cargo.toml` (`rust-version`) |
| `ci.yml` (manual) | **Actions → CI → Run workflow** | All of the above plus macOS, and optimized release builds for Linux, Windows and macOS, downloadable from the run page |
| `audit.yml` | Dependency changes, every Monday, or manually | `cargo audit` against the RustSec advisory database |
| `release.yml` | A pushed `v*` tag, or manually as a dry run | Installers for Windows, macOS and Linux plus the command-line tool, attached to a draft release (see [Releasing](#-releasing)) |
| `dependabot.yml` | Every Monday | Pull requests updating Cargo dependencies and GitHub Actions: Tauri crates together, other compatible updates together, breaking updates one by one |

macOS only runs manually because GitHub bills macOS minutes at 10× (and Windows at 2×) for private repositories.

To run the same checks locally:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## 🚀 Releasing

The version lives in one place: `version` under `[workspace.package]` in the root `Cargo.toml`. The app, installers and CLI all take it from there.

1. Set the new version, e.g. `version = "0.2.0"`, and run `cargo check` so `Cargo.lock` picks it up. Commit both and push.
2. Tag the commit and push the tag:

   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The **Release** workflow checks that the tag matches the version, then creates a **draft** release with generated notes and attaches:

   | Platform | Files |
   |---|---|
   | 🪟 Windows x64 | `.msi` installer, `-setup.exe` (NSIS) installer, `unlost-cli-…-windows-x64.zip` |
   | 🍎 macOS (Apple Silicon) | `.dmg`, `unlost-cli-…-macos-arm64.tar.gz` |
   | 🐧 Linux x64 | `.AppImage`, `.deb`, `.rpm`, `unlost-cli-…-linux-x64.tar.gz` |
   | 🔐 All | `SHA256SUMS.txt` |

4. Review the draft on GitHub's Releases page and publish it.

To try the builds without releasing anything, open **Actions → Release → Run workflow**. The installers then appear as downloadable artifacts on the run page for 7 days. A full run uses roughly 100–150 billed minutes on a private repository, mostly for macOS.

The installers are not code-signed, since that needs paid certificates:

- 🪟 **Windows** shows a SmartScreen warning on first launch: *More info → Run anyway*.
- 🍎 **macOS**: the app is ad-hoc signed. The first time, right-click it and choose *Open*, or allow it under *System Settings → Privacy & Security*.

To sign properly later, add a Windows code-signing certificate, or an Apple Developer ID with notarization, following [Tauri's distribution guides](https://v2.tauri.app/distribute/).

## 💻 Command line

```text
unlost verify <SOURCE> <BACKUP>... [--quick] [--algorithm blake3|sha256] [--report FILE.csv|.json]
                                   [--copy-missing] [--only cr3,jpg] [--ignore PATTERN] [--ignore-case] [-j N]
unlost manifest <FOLDER> [-o FILE.unlost.json] [--algorithm …] [--checksums]
```

```powershell
# Full check of a card against two backup drives
unlost verify E:\ "D:\Photos\2026-12-09 Wedding" "F:\Offsite\2026-12-09 Wedding"

# Quick check, RAW files only, save a spreadsheet report
unlost verify E:\DCIM D:\Photos\Card --quick --only cr3,arw,nef --report check.csv

# Fingerprint the card before formatting it, then check the backup against it later
unlost manifest E:\ -o D:\Photos\card-2026-12-09.unlost.json
unlost verify D:\Photos\card-2026-12-09.unlost.json D:\Photos\Card
```

`SOURCE` can be a folder or a fingerprint file. Exit codes: `0` everything is safely backed up, `1` problems found, `2` the check could not run (bad path, cancelled). That makes it easy to use in scheduled tasks. `--checksums` also writes a `b3sum`/`sha256sum`-compatible list next to the fingerprint.

## 🧾 Fingerprint format

A fingerprint is plain JSON:

```json
{
  "format": "unlost-manifest",
  "version": 1,
  "algorithm": "blake3",
  "createdAt": "2026-12-09T08:30:00Z",
  "root": "E:\\",
  "fileCount": 412,
  "totalBytes": 25312051200,
  "files": [
    { "path": "DCIM/100CANON/IMG_0001.CR3", "size": 61440000, "modified": "2026-12-08T14:02:11Z", "hash": "6437b3ac…" }
  ]
}
```

## 🚧 Limitations

- After copying, a copy is read back through the operating system. A file the OS still has in its cache can read back correctly even if the drive wrote it badly. Run a full check again after unplugging and reconnecting the drive for the strongest guarantee.
- Symbolic links and junctions are skipped, not followed. Empty folders and timestamps are not compared.
- Corrupted or wrong-size copies are reported but never replaced automatically. Delete them and use *Copy missing files* if you want them recopied.

## 📄 License

Unlost is dual-licensed under either of

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Unlost by you, as defined in the Apache-2.0 license, shall be dual-licensed as above, without any additional terms or conditions.
