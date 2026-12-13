# Skyline foundation

Status: read-only development build, version 0.0.6. M0/M1 remain partial
until the platform and performance evidence in AGENTS.md is recorded.

## Decisions

- Rust 1.100.1 is pinned in `rust-toolchain.toml` for local builds and CI.
  The workspace declares the same minimum. Cargo.lock pins the graph and direct
  versions are exact.
- skyline-core owns deterministic services/models/storage; skyline-desktop owns
  presentation/background jobs. skyline-cli exercises the same services offline.
- egui/eframe 0.33.3 is the initial native prototype (MIT OR Apache-2.0), using
  OpenGL/glow, bundled fonts and AccessKit. It renders visible rows and wakes on
  input/worker notifications. It has Linux/X11 and Wayland paths and no browser runtime.
  This documented API pin is sufficient for the prototype; it is not the latest
  available release. Windows evaluation must confirm this provisional selection.
- Alternatives: Iced's application/message structure adds setup to this small
  prototype; Slint's declarative UI/accessibility merits evaluation but its licensing
  options require owner review. egui trades native appearance for a small Rust UI;
  keyboard/accessibility/scaling and resource use must be measured on Windows.
- SQLite through rusqlite uses bundled SQLite (C, public domain), isolated in
  store.rs. Transactions avoid inventing crash-safe replacement rules for a JSON
  store. Native windowing/graphics/compiler/OS dependencies are permitted boundaries;
  all application logic stays in Rust. No JavaScript or web frontend is used.
- Proposed validation targets: Windows 11 x64 and Windows 10 22H2 x64, not a claim
  of tested compatibility or Microsoft support. Linux GUI support remains deferred.
- The code license awaits owner selection; distribution requires a notices review.

## Workflow and boundaries

Imports use the DAT header name as the system label by default, with any explicit
custom override accepted. System identity requires matching catalog byte evidence,
never filename/extension inference. Import preserves
exact XML bytes in an immutable SHA-256 snapshot with local origin, timestamp, DAT
name/version, format, and unknown license status. External DOCTYPE identifiers are
inert; internal DTD subsets/entities are rejected. UTF-8 Logiqx only, capped at
128 MiB, one million entries, 32 levels and 8192 bytes per attribute/header field. Valid empty catalogs and unspecified
sizes are accepted; descriptive reference header fields are retained.
Failed imports retain prior catalogs. Local import and scan perform no provider requests. See [online services](game-database.md) for explicit actions.

Digest indexes find candidates; comparisons check all supplied supported digests
and expected size. CRC-only results have reduced confidence, nodump cannot verify,
and suspect flags survive exact matches. Conflicting identities stay ambiguous.
Contradictory partial evidence stays Unknown with rejection details; reference
mismatch requires a future user-selected expectation. Each file is verified on its
own: a game listing several files (alternatives such as revisions, or set parts) notes
that set completeness is not checked. Unsupported digest requirements remain
read-only/Unsupported. Entries are indexed database rows looked up per file. Catalog names retain
raw region/revision/language text; structured metadata extraction is pending.

Recursive scans stream ROM-like files (common loose extensions, plus extensions active
DATs declare other than everyday document/media/save/program types) through
CRC32/MD5/SHA-1/SHA-256 in one pass, and any other file only when its size equals an
active catalog entry's size. Unmatched files that are not ROM-like or read as text are
Other files, hidden from the default view. This policy enables custom extensions,
without a system-specific code change. Known archives/disc containers/packages cannot opt into loose checks through
a DAT. Matching also refuses to verify a container entry by whole-file hashes.
Recognized copier/emulator headers get a second, header-free digest set in the same
read, compared only when the whole file has no candidate; no byte-order conversion
or source writes occur. See docs/formats.md.
Relative-prefix exclusions and cancellation are supported. Symlinks and junctions
are skipped (other Windows reparse points such as OneDrive placeholders are hashed); recursion is capped at 128, records at 100,000. Size/mtime changes and
Unix file identity are checked. The prototype assumes a stable directory tree;
hardened descriptor-relative traversal against concurrent parent swaps remains
required before an executor. Every scan rehashes; no size/mtime hash cache exists.

One background job includes database I/O. A bounded 16-message channel throttles
progress to 100 ms. Cancellation checks parser events, entries and 64 KiB reads.
Completed scans transactionally replace the last saved collection. Cancelled/failed
scans retain saved data; the prior completed collection remains visible. SQLite uses WAL/FULL synchronous.
Results are historical evidence. Search/sort runs on bounded in-memory rows on the
GUI thread; measure it and move/index/page it if the target is exceeded.

Database schema 4 records a parser revision for each derived catalog cache and one
bounded preferences row. Opening schema 1 acquires an immediate transaction, checks
each preserved snapshot's SHA-256/size and reparses its entries, keeping original
origin/provider/license/time. Snapshot bytes and saved scan evidence remain unchanged.
Failures/cancellation roll back the entire migration. No original DAT file, network
request or database deletion is needed. Increment PARSER_REVISION for future semantic
parser changes; newer schemas/parser caches reject older readers.

Schema 3 additionally separates immutable catalog history, deliberate manual imports,
folder membership, and intake reports. Compact automatic-label/entry-count fields
allow fingerprint-cache hits without XML parsing or full catalog JSON decoding.
Folder sync runs inside an immediate transaction. Input read/parse failures are
per-file; DB failures, cancellation and aggregate limits roll back the whole batch.
Replaced/removed files retire from activation, retaining snapshots and scan evidence.
The desktop uses the selected source. The CLI supports a managed-only index, a folder-only index and all active catalogs. See [catalog folders](catalog-folders.md) for complete activation rules.

Preferences revision 3 adds managed source selection and two default-off network options. Preferences include the DAT folder, ROM path, exclusions, query, family/status filters
and sort. Revision 2 retires the previous single-catalog selection and maps saved
system filters to display families. Older manual imports/overrides remain stored;
folder intake always uses each DAT's own label. Display grouping never rewrites
provenance or changes the matching identity. Extension hints for unmatched files are
labelled and cannot establish verification. Only collection-relevant families appear
in the main UI; all catalog and intake diagnostics remain accessible in disclosures.

Changes save after a 500 ms idle debounce via the job worker. Jobs delay that save
until idle; quit flushes the latest edit after an outstanding writer finishes.
Malformed preferences fall back visibly without overwriting the startup payload.
Restoring preferences does not start an import or scan. Controls wait for initial
restoration before accepting edits. JSON preferences remain capped at 1 MiB.

rfd 0.15.4 supplies native folder pickers on a worker, parented to eframe. Choosing
a DAT folder explicitly requests indexing; this supersedes the old fill-path-only
DAT picker. Choosing a ROM folder fills the path; **Scan and verify** stays explicit.
Custom-folder scans refresh that source first. Managed scans use the installed database directly. A previously indexed offline source uses
its saved active references with a visible warning; an unavailable new source stops
the scan. Cancellation closes no windows or source files unexpectedly. While a picker
holds parent handles, quitting waits for it to return and does not start a new intake.
Interactive Windows/Linux dialog checks still need platform validation.

## Open work

Structured metadata, expected-entry selection, per-system preference profiles,
Windows GUI/accessibility/scaling, interactive dialog validation and resource/latency
baselines. 7z/RAR and disc adapters, planning, copy/move, journals/history,
recovery and undo are not implemented.
