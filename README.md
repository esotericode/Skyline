# Skyline

A Rust desktop ROM manager for offline identification, explainable verification and
file preservation across many systems. **0.0.4 is a read-only development build**
for loose and zipped cartridge files and local Logiqx XML DATs. NES, SNES, Nintendo 64, GBA,
DS, Sega, Atari, PC Engine, Neo Geo Pocket, WonderSwan and other loose representations
share the same byte-verification pipeline. See [format coverage](docs/formats.md)
for the supported workflow and remaining adapters. The [managed game database](docs/game-database.md) installs
No-Intro in one click. Custom DAT folders still work. On 2026-12-12 Skyline
imported all 260 catalogs and 1,406,334 entries from the unfiltered release. Read [AGENTS.md](AGENTS.md)
for project requirements and progress.

## Build

Install [Rust with rustup](https://rustup.rs/); the repo pins Rust 1.99.0. Windows
needs MSVC C++ build tools and the Windows SDK. Install CMake and NASM for native TLS builds if required by AWS-LC. Linux development needs a C compiler,
pkg-config, X11/XKB/OpenGL libraries (Ubuntu: `build-essential pkg-config libx11-dev
libxkbcommon-dev libxi-dev libgl1-mesa-dev`). SQLite is bundled.

```sh
cargo build --locked --workspace
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo run --locked -p skyline-desktop
```

## Previous Windows testing release

The public 0.0.3 build predates the managed database and online lookup.

Get [Skyline 0.0.3 for Windows x64](https://github.com/esotericode/Skyline/releases/tag/v0.0.3).
Download `Skyline-v0.0.3-windows-x64.zip`, extract it and run `Skyline.exe`.
No installer is needed; OpenGL 2 or newer is required. The release includes SHA-256
checksums, source/build provenance and known limitations. It is an unsigned testing
prerelease, with native Windows GUI acceptance still pending.

The Windows executable bytes are the same checked development build from source
097518d0; publication corrects package documentation without recompiling or changing
binaries. Version 0.0.3 appears in the header, About window and window title.

## Development builds

Routine CI checks builds on Windows and Linux. Manual workflow runs can package
Actions artifacts (signed-in GitHub users; 30-day retention), named
`Skyline-v<version>-dev.<commit>-<platform>`. Every different distributed testing
build needs a fresh shared version. Main pushes do not automatically upload a newly
rebuilt package under a version that has already been distributed.

A main commit explicitly marked `[release windows]` publishes the checked Windows
artifact pinned in `.github/windows-release.json`, after both platform checks pass.
The publisher verifies source/run/artifact provenance and every package checksum,
preserves executable bytes, refuses conflicting published assets, and publishes a
prerelease with checksums. See [versioning](docs/versioning.md).

## Try it

1. Click **Download game database** to retrieve the complete No-Intro catalog
   from Fresh1G1R on GitHub. The download is about 100 MB. You can also choose
   **Use a custom DAT folder** or scan without references.
2. Choose your ROM folder, then **Scan and verify**. The scanner works offline
   and leaves your originals in place. Use **Cancel** or Escape to stop.
3. Select a system, search, filter or sort. Select a file for calculated hashes,
   expected values and reference sources. Right-click to reveal a file or copy
   its path. For a ZIP member, these actions refer to the ZIP.
4. In **Settings**, check for updates, opt into weekly updates, or switch between
   the saved game database and a [custom DAT folder](docs/catalog-folders.md).
   **Active catalog details** lists the current references and import issues.
5. Optional **Hasheous** lookups are disabled by default. Once enabled, select
   an **Unknown** file and click **Look up on Hasheous** to send only its SHA-1
   for a suggestion. This can identify the title. Suggestions leave local
   verification unchanged. [Network and privacy details](docs/game-database.md).

Unmatched files may supply a clearly labelled system hint from an extension, allowing
Skyline to mention a missing relevant catalog. Hints never verify a file. Hashes and
expected sizes select actual matches; conflicting identities remain Ambiguous.
Unrelated catalog variants or broken reference files do not generate popups.

All scans reread bytes and preserve originals. Unknown does not mean corrupt;
CRC-only has reduced confidence; matching a bad dump preserves its flag. Shared bytes
across system identities remain Ambiguous. ROMs inside ZIP files are checked like
loose files, one row per member; 7z/RAR, disc images and other containers are visibly
Unsupported. Recognized NES/Atari 7800/Lynx/SNES copier headers are
excluded for a second comparison when the whole file has no match, and the details
say so; the file is never changed. **Format & headers** shows detected headers, catalog expectations and loader notes.
Byte order (N64 .v64/.n64) is identified by signature when available and is not converted. File
organization and mutations are deferred.

Catalogs, exact snapshots and the last completed scan persist in
`%LOCALAPPDATA%\Skyline` on Windows; Linux development uses `$XDG_DATA_HOME/Skyline`
or `~/.local/share/Skyline`. Override with `SKYLINE_DATA_DIR`. Cancelled/failed scans
retain saved data; cancellation keeps the previous collection visible. Evidence is historical:
rescan after file/reference changes. The DAT folder, ROM path, exclusions, search,
system/status filters and sorting preferences are saved locally and restored at startup.
Choosing a DAT folder starts indexing; a ROM scan still requires **Scan and verify**.
Manual path entry remains available if a native picker is unavailable.

Unchanged DATs are fingerprinted without reparsing. Duplicate copies share a snapshot.
A broken replacement keeps that path's last working catalog; other valid DATs still load.
Removed/replaced files stop supplying future scans, while immutable snapshots and
historical results remain stored. Cancellation and storage/limit failures roll back
folder activation. Saved references work when a previously indexed folder is offline;
Skyline shows when it uses them. Intake limits are documented in [catalog folders](docs/catalog-folders.md).

Older databases upgrade automatically from their preserved DAT snapshots. Catalog
provenance and historical scan results are retained; rescan to use refreshed catalog
entries. There is no need to delete the database or import the same DAT again.

## Internal CLI

Keep the database outside the ROM folder when possible:

```sh
cargo run --locked -p skyline-core --bin skyline-cli -- --version
cargo run --locked --release -p skyline-core --bin skyline-cli -- update-database ./skyline.sqlite3
cargo run --locked --release -p skyline-core --bin skyline-cli -- scan ./skyline.sqlite3 ./roms --managed
cargo run --locked -p skyline-core --bin skyline-cli -- import-folder ./skyline.sqlite3 ./dats
cargo run --locked -p skyline-core --bin skyline-cli -- scan ./skyline.sqlite3 ./roms --dats ./dats Backups
```

CLI output is JSON evidence. Tests use disposable synthetic bytes and no network.
`auto` uses the DAT header as the system label; an explicit custom label also works.
Without a source flag, the CLI scans against all active catalogs, including the
managed database and manual imports. Use `--managed` to limit verification to the
downloaded database. Use `import-folder` to index or refresh a custom folder before
selecting it with `--dats`. Retired snapshots stay in the scan history.

See [architecture](docs/architecture.md), [versioning](docs/versioning.md),
[dependency notices](docs/dependencies.md), [performance](docs/performance.md), and
[changelog](CHANGELOG.md). Native Windows GUI acceptance remains pending;
Linux core checks do not establish desktop support. Code license awaits owner choice.
