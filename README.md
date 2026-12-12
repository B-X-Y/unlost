<p align="center">
  <img src="desktop/icons/icon.svg" width="112" height="112" alt="Unlost logo">
</p>

<h1 align="center">Unlost</h1>

<p align="center">
  <strong>Know your backup is complete and undamaged before you format the card.</strong>
</p>

<p align="center">
  <a href="https://github.com/B-X-Y/unlost/actions/workflows/ci.yml"><img src="https://github.com/B-X-Y/unlost/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="#-license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0"></a>
  <img src="https://img.shields.io/badge/Rust-1.94%2B-dea584?logo=rust&amp;logoColor=white" alt="Rust 1.94+">
  <a href="https://v2.tauri.app/"><img src="https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&amp;logoColor=white" alt="Tauri 2"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-5c7cfa" alt="Platforms: Windows, macOS, Linux">
</p>

<p align="center">
  <a href="https://unlost.dev">Website</a> ·
  <a href="https://github.com/B-X-Y/unlost/releases/latest">Download</a> ·
  <a href="https://unlost.dev/guide.html">User guide</a> ·
  <a href="https://unlost.dev/cli.html">Command line</a> ·
  <a href="https://unlost.dev/how-it-works.html">How it works</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/results-dark.png">
    <img src="docs/assets/results-light.png" alt="Unlost after a full check of a memory card against two backups: one backup is fine, the other is missing 2 photos, has 1 corrupted photo and 1 video that was cut short.">
  </picture>
</p>

Unlost compares your originals with your backups, file by file, and shows you anything that is **missing, cut short or silently corrupted**. It is built for photographers and videographers copying a memory card to one or more drives, and just as useful for anyone copying files they can't afford to lose.

It comes as a 🖥️ desktop app and a ⌨️ command-line tool (`unlost`) for Windows, macOS and Linux. Both run on the same Rust engine, work offline and need no account.

## ✨ Features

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

## 🔒 Your originals are read-only

- Original files are only ever opened for reading. Unlost never renames, moves, changes or deletes them.
- Save fingerprints and checksum lists outside the originals. Save reports outside all folders being checked and use a different name from the input fingerprint.
- If either folder is inside the other, Unlost excludes the inner folder when scanning the outer one. Copying requires separate folders.
- Copying missing files is optional and writes only into the backup. Existing files are never overwritten. Each copy goes to a temporary `*.unlost-partial` file, is flushed to disk, read back and compared with the original by hash, and only then renamed into place.

## 📦 Installation

Download the installer for your system from the [latest release](https://github.com/B-X-Y/unlost/releases/latest):

| Platform | Desktop app | Command-line tool |
|---|---|---|
| 🪟 Windows x64 | `.msi` or `-setup.exe` installer | `unlost-cli-…-windows-x64.zip` |
| 🍎 macOS (Apple Silicon) | `.dmg` | `unlost-cli-…-macos-arm64.tar.gz` |
| 🐧 Linux x64 | `.AppImage`, `.deb` or `.rpm` | `unlost-cli-…-linux-x64.tar.gz` |

Each release also lists a `SHA256SUMS.txt` to check your download.

The installers are not code-signed yet, so the first launch needs one extra click:

- 🪟 **Windows**: if SmartScreen says it protected your PC, choose *More info → Run anyway*.
- 🍎 **macOS**: right-click Unlost and choose *Open*, or allow it under *System Settings → Privacy & Security*.

The command-line archives hold a single `unlost` binary (`unlost.exe` on Windows); put it in a folder on your `PATH`. With a Rust toolchain you can also install it straight from the repository:

```sh
cargo install --git https://github.com/B-X-Y/unlost --locked unlost-cli
```

See the [user guide](https://unlost.dev/guide.html#install) for step-by-step installation help.

### 🔨 Building from source

You need Rust 1.94 or later and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. On Windows that means the Visual Studio C++ Build Tools; WebView2 is already part of Windows 10 and 11.

```sh
cargo build --release -p unlost-desktop     # desktop app: target/release/unlost-desktop
cargo build --release -p unlost-cli         # command line: target/release/unlost
```

To build installers (MSI/NSIS on Windows, DMG on macOS, AppImage/deb/rpm on Linux), install the Tauri CLI and run it from `desktop/`:

```sh
cargo install tauri-cli --version "^2"
cd desktop
cargo tauri build
```

## 🚀 Usage

### Desktop app

1. **Choose the originals**: a memory card, a camera import, a working drive, or a fingerprint you saved earlier. Drag and drop works too.
2. **Add your backups**: one drive or several. Unlost checks them all in one run.
3. **Pick how thorough**: a quick check of names and sizes, or a full check that compares the contents of every file. Then click **Verify backup**.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/setup-dark.png">
    <img src="docs/assets/setup-light.png" alt="Unlost's setup screen: a memory card as the originals, two backup folders, and a full check with BLAKE3 selected.">
  </picture>
</p>

The results show one tab per backup with a count for each kind of problem. From there you can filter the list, open a file's folder, copy the missing files into the backup, or export a report. The [user guide](https://unlost.dev/guide.html) walks through every screen and suggests a safe routine for formatting cards.

### Command line

```text
unlost verify <SOURCE> <BACKUP>... [--quick] [--algorithm blake3|sha256] [--report FILE.csv|.json]
                                   [--copy-missing] [--only cr3,jpg] [--ignore PATTERN] [--ignore-case] [-j N]
unlost manifest <FOLDER> [-o FILE.unlost.json] [--algorithm …] [--checksums] [--force]
```

```powershell
# Full check of a card against two backup drives
unlost verify E:\ "D:\Photos\2026-12-09 Wedding" "F:\Offsite\Wedding 2026"

# Quick check, RAW files only, save a spreadsheet report
unlost verify E:\DCIM D:\Photos\Card --quick --only cr3,arw,nef --report check.csv

# Check, then copy whatever is missing (every copy is checked by hash)
unlost verify E:\ "D:\Photos\2026-12-09 Wedding" --copy-missing

# Fingerprint the card before formatting it, then check the backup against it later
unlost manifest E:\ -o D:\Photos\card-2026-12-09.unlost.json
unlost verify D:\Photos\card-2026-12-09.unlost.json D:\Photos\Card
```

`SOURCE` can be a folder or a fingerprint file. Use `--checksums` for a separate `b3sum` or `sha256sum` list. Unlost checks both output names before it starts. To replace existing outputs, pass `--force`.

Exit code `0` means the selected check passed or the fingerprint was saved. A quick check compares names and sizes only. Exit code `1` means problems were found. Exit code `2` means the operation could not run, selected no originals, or was cancelled. The [command-line reference](https://unlost.dev/cli.html) covers every option.

### 🚦 What each result means

| Status | Meaning |
|---|---|
| ✅ OK | Present; identical in a full check, same size in a quick check |
| ❌ Missing | In the originals, not in the backup |
| 💥 Corrupted | Same name and size, different contents (full check only) |
| 📏 Size differs | Usually an interrupted copy |
| ⚠️ Unreadable | Could not be read on one side, so it could not be checked |
| ➕ Only in backup | Extra file in the backup. Not counted as a problem |

## 🧾 Fingerprint format

Unlost saves a fingerprint only when at least one file was selected and every selected item was readable. If a read fails, it lists the errors and leaves both outputs untouched.

The fingerprint is plain JSON. This example covers a single file containing `abc`.

```json
{
  "format": "unlost-manifest",
  "version": 1,
  "toolVersion": "0.1.0",
  "createdAt": "2026-12-09T08:30:00Z",
  "root": "E:\\",
  "algorithm": "blake3",
  "fileCount": 1,
  "totalBytes": 3,
  "files": [
    { "path": "notes.txt", "size": 3, "modified": "2026-12-08T14:02:11Z", "hash": "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85" }
  ]
}
```

## 🚧 Limitations

- After copying, a copy is read back through the operating system. A file the OS still has in its cache can read back correctly even if the drive wrote it badly. Run a full check again after unplugging and reconnecting the drive for the strongest guarantee.
- Symbolic links and junctions are skipped, not followed. Empty folders and timestamps are not compared.
- Corrupted or wrong-size copies are reported but never replaced automatically. Delete them and use *Copy missing files* if you want them recopied.

## 🤝 Contributing

Bug reports, ideas and pull requests are welcome. If you're planning a larger change, please open an issue first so we can talk it through. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to set up the project, run the checks and find your way around the code.

## 📄 License

Unlost is dual-licensed under either of

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Unlost by you, as defined in the Apache-2.0 license, shall be dual-licensed as above, without any additional terms or conditions.
