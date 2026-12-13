# Game database and online identification

Skyline 0.0.4 can install the unfiltered No-Intro collection from the desktop.
Start with **Download game database**, or keep your existing folder under
**Settings → Custom DAT folder**. Both sources use the same local verification
rules. Switching sources changes the next scan. Existing scan results retain their
original evidence until you scan again.

## When Skyline goes online

| Action | Destination | Information sent |
| --- | --- | --- |
| Download game database, Check for updates | GitHub release API and GitHub release downloads | Skyline version, release request and cached ETag when available |
| Optional weekly updates | Same as manual update | Same as manual update |
| Look up on Hasheous | Hasheous | The selected unknown file's SHA-1 in the URL and Skyline version |
| Scan, filter, view details, import a custom DAT folder, use the saved database | None | None |

As with other HTTPS requests, providers can see the connecting IP address.
A known hash can reveal a title. Enable **Hasheous** in Settings, select a file
marked **Unknown** and explicitly request a lookup in its details. For a ZIP
member the hash covers the decompressed member. No filenames, folder paths,
ROM bytes or additional hashes are sent. Suggestions and misses are cached
in memory until the option is disabled or Skyline exits. They never change
verification status or enter the local catalog. There is no automatic fallback.

Both network preferences default off, including when upgrading. With weekly
updates enabled, a check runs when seven days have elapsed since the last
successful check, while the managed source is active and the app is open and
idle. An overdue check can run after the next launch. No OS task is installed.
A failed or cancelled automatic attempt waits a day in the current session.
Manual checks remain available subject to provider cooldowns. Requests are
serialized by the desktop job worker. Browsing remains available during updates.

## Source and access review, 2026-12-12

- [Fresh1G1R](https://github.com/UnluckyForSome/Fresh1G1R#-how-can-i-use-this)
  publishes script-friendly release ZIPs. Its old repository folders have been
  retired. Skyline uses the **Original** archive so region and revision filters
  cannot hide evidence. No DAT-o-MATIC scraping or Git checkout is involved.
- [GitHub releases](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)
  supply the version, exact asset URL, size and SHA-256. The request is
  `GET https://api.github.com/repos/UnluckyForSome/Fresh1G1R/releases/latest`.
  The allowed archive path is
  `https://github.com/UnluckyForSome/Fresh1G1R/releases/download/{tag}/Fresh1G1R-Original-No-Intro.zip`.
  HTTPS release redirects are limited to four. Matching ETags or an unchanged
  digest and size avoid re-downloading. A GitHub checksum checks the transfer
  against the release manifest. Both originate at GitHub.
- [No-Intro terms](https://datomatic.no-intro.org/terms.html) describe data
  reuse subject to the rights the provider controls and dataset exceptions.
  Skyline downloads on the user's behalf. No DAT pack, ROM or artwork ships
  with the application.
- [Hasheous](https://github.com/gaseous-project/hasheous) documents public
  hash matching and rate limits. Its [API definition](https://hasheous.org/swagger/v1/swagger.json)
  lists `GET /api/v1/Lookup/ByHash/sha1/{sha1}`. The client accepts only 40 hex
  digits, disables redirects, limits JSON to 1 MiB and checks any supplied
  signature SHA-1. A 404 is a miss. No account, API token or vote is used.
- [GitHub request guidance](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api)
  covers conditional requests and throttling. Skyline stops on failures, honors
  Retry-After and exhausted GitHub reset times on rate-limit errors, and persists
  per-provider cooldowns in SQLite. There is no retry loop.

## Local storage and recovery

The December 12 archive measured 94.5 MiB compressed and about 649 MiB in a
fresh local database. Allow additional space for temporary downloads, the
SQLite write-ahead log, sorting, retained evidence and compaction. Each archive
is streamed into a temporary file with a 256 MiB cap. The installer checks
the exact length and digest before opening the ZIP. It accepts up to 4,096
flat, unencrypted DAT members. It rejects links, overlapping members, invalid
names, truncation, excess expansion and parse errors. No archive pathname
is used to create a file. Limits are 128 MiB per DAT, 2 GiB total, a million
entries per file and ten million active entries. A new release with zero
entries or less than half the prior number of catalogs or entries is rejected.

A single SQLite transaction updates the managed membership, immutable snapshots,
derived entries and release receipt. Cancellation or failure before commit rolls
back the transaction. Cancellation waits for safe boundaries, including any
current network read or index statement. A post-commit compaction warning does
not undo a successful update. The old database remains usable during outages.
Local folders keep their [independent import rules](catalog-folders.md).

The reserved source key is separate from absolute folder keys. Snapshots with
the same content and system can be shared. The original import provenance stays
with that snapshot, while the managed receipt records the installed release.
A read transaction pins catalog IDs and entries together for each scan.
