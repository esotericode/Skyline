//! Managed references share immutable catalog snapshots with local imports.
//! Only membership and the release receipt belong to the managed source.
use super::*;
use crate::{
    catalog_folder::MAX_FOLDER_FILES,
    online::{DatabaseInfo, Progress},
};
use anyhow::ensure;
use std::io::{BufReader, Read, Seek};
use zip::ZipArchive;

// Local folders always have absolute keys. Never pass this name to filesystem APIs.
const KEY: &str = "skyline:managed/no-intro";

impl Store {
    pub fn managed_summary(&self) -> Result<ReferenceSummary> {
        self.summary_for_key(Some(KEY.into()))
    }
    pub fn managed_index(&self) -> Result<CatalogIndex> {
        self.index_for_key(Some(KEY.into()))
    }
    pub fn database_info(&self) -> Result<Option<DatabaseInfo>> {
        receipt(&self.db)
    }

    pub(crate) fn provider_pause(&self, provider: &str) -> Result<u64> {
        Ok(self
            .db
            .query_row(
                "SELECT until FROM provider_pauses WHERE provider=?1",
                [provider],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default())
    }
    pub(crate) fn pause_provider(&self, provider: &str, until: u64) -> Result<()> {
        self.db.execute("INSERT INTO provider_pauses VALUES (?1,?2) ON CONFLICT(provider) DO UPDATE SET until=max(until,excluded.until)",params![provider,until])?;
        Ok(())
    }

    pub(crate) fn mark_checked(&mut self, mut info: DatabaseInfo, at: u64) -> Result<DatabaseInfo> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            receipt(&tx)?.is_some_and(|r| r.sha256 == info.sha256),
            "Game database changed during the check. Refresh again."
        );
        info.checked = at;
        save_receipt(&tx, &info)?;
        tx.commit()?;
        Ok(info)
    }

    pub(crate) fn install_database(
        &mut self,
        file: impl Read + Seek,
        mut info: DatabaseInfo,
        previous: Option<&DatabaseInfo>,
        cancel: &Cancellation,
        mut progress: impl FnMut(Progress),
    ) -> Result<DatabaseInfo> {
        let mut zip = ZipArchive::new(BufReader::new(file)).context("Opening No-Intro ZIP")?;
        ensure!(
            (1..=MAX_FOLDER_FILES).contains(&zip.len()),
            "Invalid game database archive count"
        );
        ensure!(
            !zip.has_overlapping_files()?,
            "Overlapping database archive entries"
        );
        let total = zip.len();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            receipt(&tx)?.as_ref() == previous,
            "Game database changed during the download. Refresh again."
        );
        // Everything up to commit is reversible, including deletions and new entries.
        save_receipt(&tx, &info)?;
        tx.execute("DELETE FROM catalog_files WHERE folder=?1", [KEY])?;
        let deferred = reference::defer_indexes_if_empty(&tx)?;
        let mut bytes_read = 0;
        let mut seen = BTreeSet::new();
        for i in 0..total {
            cancel.check()?;
            let mut file = zip.by_index(i)?;
            let name = file.name()?.into_owned();
            ensure!(
                file.is_file()
                    && !file.encrypted()
                    && name.len() <= 512
                    && !name.contains(['/', '\\', ':'])
                    && !name.chars().any(char::is_control)
                    && name.to_ascii_lowercase().ends_with(".dat"),
                "Unexpected file in game database archive"
            );
            let size = file.size();
            ensure!(
                (1..=MAX_DAT_BYTES).contains(&size),
                "Invalid DAT size for {name} (maximum {} MiB)",
                crate::catalog::MAX_DAT_MIB
            );
            bytes_read += size;
            ensure!(
                bytes_read <= MAX_FOLDER_BYTES,
                "Unpacked database exceeds the 2 GiB limit"
            );
            progress(Progress::Index(i, total, name.clone()));
            let mut bytes = Vec::with_capacity(size as usize);
            let mut buffer = [0u8; 64 * 1024];
            loop {
                cancel.check()?;
                let n = file
                    .read(&mut buffer)
                    .with_context(|| format!("Reading {name}"))?;
                if n == 0 {
                    break;
                }
                ensure!(bytes.len() + n <= size as usize, "Oversized member {name}");
                bytes.extend_from_slice(&buffer[..n]);
            }
            ensure!(bytes.len() == size as usize, "Truncated member {name}");
            let sha = format!("{:x}", Sha256::digest(&bytes));
            let existing: Option<(String, usize)> = tx
                .query_row(
                    "SELECT system,entry_count FROM catalogs
                     WHERE sha256=?1 AND automatic=1 AND parser_revision=?2",
                    params![sha, PARSER_REVISION],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (system, count) = if let Some(cached) = existing {
                cached
            } else {
                let origin = format!("{}#{name}", info.url);
                let mut catalog = parse_dat(&bytes, Path::new(&origin), "", cancel)
                    .with_context(|| format!("Importing {name}"))?;
                catalog.provenance.provider = "No-Intro via Fresh1G1R (Original)".into();
                catalog.provenance.license_reference =
                    Some("https://datomatic.no-intro.org/terms.html".into());
                catalog.provenance.license_review_date = Some("2026-12-12".into());
                let system = catalog.provenance.system.clone();
                let count = catalog.entries.len();
                insert_catalog(
                    &tx,
                    &ImportedCatalog {
                        catalog,
                        snapshot: bytes,
                    },
                    cancel,
                )?;
                (system, count)
            };
            if seen.insert(sha.clone()) {
                info.catalogs += 1;
                info.entries += count;
                ensure!(
                    info.entries <= MAX_FOLDER_ENTRIES,
                    "Database exceeds the entry limit"
                );
            }
            tx.execute(
                "INSERT INTO catalog_files VALUES (?1,?2,?3,?4)",
                params![KEY, name, sha, system],
            )?;
        }
        ensure!(info.entries > 0, "Downloaded database has no ROM entries");
        if let Some(old) = previous {
            ensure!(
                info.entries * 2 >= old.entries && info.catalogs * 2 >= old.catalogs,
                "The new database lost more than half its coverage. Previous version retained."
            );
        }
        progress(Progress::Finishing);
        if deferred {
            reference::build_indexes(&tx, cancel)?;
        }
        cancel.check()?;
        info.installed = crate::online::now();
        info.checked = info.installed;
        save_receipt(&tx, &info)?;
        prune_unused_catalogs(&tx)?;
        cancel.check()?;
        tx.commit()?;
        // Do not make activation depend on post-commit maintenance.
        if let Err(error) = self.compact(VACUUM_FREE_BYTES, 8) {
            self.warnings
                .push(format!("Database updated. Compaction deferred: {error}"));
        }
        Ok(info)
    }
}

fn receipt(db: &Connection) -> Result<Option<DatabaseInfo>> {
    let json: Option<String> = db
        .query_row(
            "SELECT json FROM catalog_folders WHERE folder=?1",
            [KEY],
            |r| r.get(0),
        )
        .optional()?;
    json.map(|s| serde_json::from_str(&s).context("Reading game database receipt"))
        .transpose()
}
fn save_receipt(tx: &Transaction<'_>, info: &DatabaseInfo) -> Result<()> {
    tx.execute("INSERT INTO catalog_folders VALUES (?1,?2) ON CONFLICT(folder) DO UPDATE SET json=excluded.json",
        params![KEY,serde_json::to_string(info)?])?;
    Ok(())
}
