# Dependency record

Direct versions are exact pins in Cargo.toml; Cargo.lock pins all transitive
versions. The [inventory](dependency-inventory.tsv) records 430 registry package
versions and their declared SPDX license expressions/repositories from Cargo
metadata on 2026-12-12, including optional/other-platform dependencies. The inventory covers the whole workspace. Binary distributions need a
separate notice bundle and license review.

| Component | Purpose | Declared license |
| --- | --- | --- |
| eframe / egui 0.33.3 | Native Rust UI, virtualized list, accessibility integration | MIT OR Apache-2.0 |
| quick-xml 0.41.0 | Local XML event parsing, no resolver | MIT |
| rusqlite 0.43.0 | Small Rust storage boundary | MIT |
| zip 9.9.0 | Read-only ZIP member inspection (Deflate via pure-Rust zlib-rs, Deflate64) | MIT |
| libsqlite3-sys 0.40.0 | Bundled SQLite C integration | MIT (wrapper); SQLite public domain |
| sha2 0.10.9 / sha1 0.10.6 / md-5 0.10.6 | Streaming digest compatibility and fingerprints | MIT OR Apache-2.0 |
| crc32fast 1.5.0 | CRC32 catalog compatibility | MIT OR Apache-2.0 |
| serde 1.0.228 / serde_json 1.0.157 | Local record serialization | MIT OR Apache-2.0 |
| anyhow 1.0.105 | Contextual local errors | MIT OR Apache-2.0 |
| libc 0.2.190 (Unix) | O_NOFOLLOW file-open constant | MIT OR Apache-2.0 |
| windows-sys 0.61.2 (Windows) | Startup-failure message box (already in the graph via winit) | MIT OR Apache-2.0 |
| rfd 0.15.4 | Native DAT/folder selection; Windows API and Linux XDG portal boundaries | MIT |
| tempfile 3.23.0 | Anonymous archive staging and disposable test directories | MIT OR Apache-2.0 |
| ureq 3.6.0 | Synchronous HTTPS on the job worker, with bounded reads and timeouts | MIT OR Apache-2.0 |
| httpdate 1.0.3 | Parse date-form Retry-After | MIT OR Apache-2.0 |
| rustls 0.23.49 and aws-lc-rs 1.20.0 | TLS with WebPKI roots and the default AWS-LC cryptographic provider | See inventory for individual licenses |

The blocking Rust client fits the existing single worker without an extra async
runtime. Rustls delegates cryptographic primitives to AWS-LC through aws-lc-sys
(C and assembly). This confines native code to the TLS provider and avoids a
separate OpenSSL installation on Windows. Shelling out to a downloader would
require a separately installed tool and expose lookup URLs as process arguments.

Source references: the versioned crates.io/Cargo metadata and upstream repository
URLs in the inventory; [egui](https://github.com/emilk/egui),
[quick-xml](https://github.com/tafia/quick-xml),
[rusqlite](https://github.com/rusqlite/rusqlite), and
[SQLite licensing](https://www.sqlite.org/copyright.html).

Native boundaries: bundled SQLite is C; MSVC/Windows SDK and system graphics/
windowing libraries support Windows; Linux uses X11 or Wayland (loaded at runtime)/XKB/OpenGL and platform
accessibility libraries. Rust UI logic does not require a browser or scripting
runtime. Native pickers use Windows dialogs and the Linux desktop portal through
local D-Bus; manual path entry remains available. macOS picker behavior is outside
the current validation targets. No application logic was moved out of Rust.
Rust/compiler tooling and OS libraries are build/runtime dependencies
distinct from application logic. AccessKit and default fonts require their own
notices in a distribution; preserve upstream bundled font notices.

Before distribution, review the selected binary's actual enabled dependencies,
upstream license text and font/native notices, run a current vulnerability audit,
and produce the required notice bundle. Resolve the application code license
separately. No third-party catalog, commercial ROM or artwork is bundled.

## Dependency review, December 12, 2026

The original pins exposed the workspace to advisories affecting XML, SQLite,
JSON, ZIP and URL handling. The managed importer and the rest of the app now
use the updated versions above. The ZIP reader continues to stream members
without extracting paths or accepting encrypted entries. The XML reader uses
XML 1.0 attribute normalization. SQLite uses checked unsigned conversions.

A local `cargo audit` 0.23.0 run using RustSec revision `9af89d8` reported
15 vulnerability matches in the pre-update lockfile and zero after the changes.
This measures matching versions, without determining reachability of each issue.
No advisories were ignored. Four unmaintained dependency warnings remain.
The Windows tree includes [ttf-parser](https://rustsec.org/advisories/RUSTSEC-2026-0192.html)
via the font stack. [zbus_names](https://rustsec.org/advisories/RUSTSEC-2026-0371.html),
[zvariant](https://rustsec.org/advisories/RUSTSEC-2026-0370.html) and
[zvariant_derive](https://rustsec.org/advisories/RUSTSEC-2026-0372.html) are
in the desktop integration stack outside the Windows dependency tree. Review
upstream replacements and rerun the audit before publication.
