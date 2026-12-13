use anyhow::{Result, bail};
use skyline_core::{
    VERSION,
    catalog::import_path,
    hash::Cancellation,
    scan::{ScanOptions, scan_folder},
    store::Store,
};
use std::path::Path;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cancel = Cancellation::default();
    match args.first().map(String::as_str) {
        Some("--version") => println!("Skyline {VERSION}"),
        Some("update-database") if args.len() == 2 => {
            let mut store = Store::open(Path::new(&args[1]))?;
            let info = skyline_core::online::update_database(&mut store, &cancel, |p| {
                if !matches!(p, skyline_core::online::Progress::Download(..)) {
                    eprintln!("{p:?}");
                }
            })?;
            println!("{}", serde_json::to_string_pretty(&info)?);
        }
        Some("import") if args.len() == 4 => {
            let system = if args[2] == "auto" { "" } else { &args[2] };
            let imported = import_path(Path::new(&args[3]), system, &cancel)?;
            let count = imported.catalog.entries.len();
            Store::open(Path::new(&args[1]))?.import_catalog(&imported)?;
            println!("Imported {count} entries into {}", args[1]);
        }
        Some("import-folder") if args.len() == 3 => {
            let mut store = Store::open(Path::new(&args[1]))?;
            let report = store.sync_catalog_folder(Path::new(&args[2]), &cancel, |_, _, _| {})?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Some("scan") if args.len() >= 3 => {
            let mut store = Store::open(Path::new(&args[1]))?;
            for warning in store.warnings() {
                eprintln!("warning: {warning}");
            }
            let mut rest = &args[3..];
            let mut dats = None;
            let mut managed = false;
            match rest.first().map(String::as_str) {
                Some("--dats") => {
                    let Some(folder) = rest.get(1) else {
                        bail!("--dats needs a DAT folder");
                    };
                    dats = Some(Path::new(folder));
                    rest = &rest[2..];
                }
                Some("--managed") => {
                    managed = true;
                    rest = &rest[1..];
                }
                _ => {}
            }
            if rest
                .iter()
                .any(|arg| matches!(arg.as_str(), "--managed" | "--dats"))
            {
                bail!(
                    "Choose one source before the exclusions, either --managed or --dats <folder>"
                );
            }
            let index = if managed {
                if store.database_info()?.is_none() {
                    bail!("Download the game database first with update-database");
                }
                store.managed_index()?
            } else {
                store.catalog_index(dats)?
            };
            if dats.is_some() && index.catalogs().next().is_none() {
                bail!(
                    "No indexed catalogs for this DAT folder. Run import-folder for this database and folder first."
                );
            }
            let options = ScanOptions {
                exclusions: rest.iter().map(Into::into).collect(),
            };
            let report = scan_folder(Path::new(&args[2]), &index, &options, &cancel, |_| {})?;
            if report.cancelled {
                bail!("Cancelled scan was not saved");
            }
            store.save_completed_scan(&report.records)?;
            println!("{}", serde_json::to_string_pretty(&report.records)?);
        }
        _ => {
            eprintln!(
                "Skyline {VERSION}\nUsage:\n  skyline-cli --version\n  skyline-cli update-database <database>\n  skyline-cli import <database> <system|auto> <DAT>\n  skyline-cli import-folder <database> <DAT-folder>\n  skyline-cli scan <database> <folder> [--managed | --dats <DAT-folder>] [excluded-relative-prefix ...]\nUse auto to take the system label from the DAT header. Scans use all active catalogs by default. Select the installed database with --managed\nor one previously indexed DAT folder with --dats.\nAll scans force rehash and are read-only. The database stores the last completed scan."
            );
            if !args.is_empty() {
                bail!("Invalid command or arguments");
            }
        }
    }
    Ok(())
}
