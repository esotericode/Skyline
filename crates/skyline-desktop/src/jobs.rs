//! Off-thread work and messages back to the desktop.
use super::*;
use std::sync::mpsc::SyncSender;

pub(super) enum Event {
    Progress(ScanProgress),
    Download(online::Progress),
    Database(
        Box<DatabaseInfo>,
        Arc<ReferenceSummary>,
        Option<String>,
        u64,
    ),
    Lookup(String, Option<Suggestion>),
    Loaded(Box<LoadedState>),
    References(Box<ReferenceState>),
    CatalogProgress(usize, usize, PathBuf),
    Scanned(Vec<FileRecord>, Vec<CollectionSystem>, String),
    Failed(String),
    SettingsSaved(Box<AppSettings>),
    SettingsFailed(String),
    PathPicked(PathChoice, Option<PathBuf>),
}

pub(super) struct LoadedState {
    pub(super) database_bytes: u64,
    pub(super) managed_info: Option<DatabaseInfo>,
    pub(super) references: Arc<ReferenceSummary>,
    pub(super) records: Vec<FileRecord>,
    pub(super) settings: AppSettings,
    pub(super) settings_warning: Option<String>,
    pub(super) intake: Option<IntakeReport>,
    pub(super) systems: Vec<CollectionSystem>,
}

pub(super) struct ReferenceState {
    pub(super) references: Arc<ReferenceSummary>,
    pub(super) intake: Option<IntakeReport>,
    pub(super) warning: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) enum PathChoice {
    Dats,
    Folder,
}

pub(super) enum Job {
    Load,
    UseDatabase {
        update: bool,
    },
    Lookup(String),
    SyncCatalogFolder(PathBuf),
    Scan {
        managed: bool,
        root: PathBuf,
        exclusions: Vec<PathBuf>,
        dat_folder: Option<PathBuf>,
    },
    SaveSettings(AppSettings),
    PickPath {
        kind: PathChoice,
        dialog: rfd::FileDialog,
    },
}

pub(super) fn run_job(
    job: Job,
    database: PathBuf,
    cancel: Cancellation,
    sender: SyncSender<Event>,
    ctx: egui::Context,
) {
    let settings_job = matches!(&job, Job::SaveSettings(_));
    let result = (|| -> Result<Event> {
        cancel.check()?;
        match job {
            Job::Load => {
                let store = Store::open_cancellable(&database, &cancel)?;
                let (mut settings, mut settings_warning) = match store.settings() {
                    Ok(settings) => (settings, None),
                    Err(error) => (
                        AppSettings::default(),
                        Some(format!(
                            "Saved preferences could not be restored; using defaults. {error:#}"
                        )),
                    ),
                };
                if !store.warnings().is_empty() {
                    let warnings = store.warnings().join(" · ");
                    settings_warning = Some(match settings_warning {
                        Some(previous) => format!("{previous} · {warnings}"),
                        None => warnings,
                    });
                }
                // Catalog metadata only; entries stay in the indexed database.
                let managed_info = store.database_info()?;
                settings.managed =
                    managed_info.is_some() && (settings.managed || settings.dat_folder.is_empty());
                let references = if settings.managed {
                    store.managed_summary()?
                } else {
                    store.reference_summary(
                        (!settings.dat_folder.is_empty())
                            .then(|| std::path::Path::new(&settings.dat_folder)),
                    )?
                };
                let records = store.collection()?;
                let systems = collection_systems(&records, &references);
                Ok(Event::Loaded(Box::new(LoadedState {
                    references: Arc::new(references),
                    records,
                    systems,
                    database_bytes: store.database_size()?,
                    managed_info,
                    intake: if settings.managed || settings.dat_folder.is_empty() {
                        None
                    } else {
                        store.catalog_folder_report(std::path::Path::new(&settings.dat_folder))?
                    },
                    settings,
                    settings_warning,
                })))
            }
            Job::UseDatabase { update } => {
                let mut store = Store::open_cancellable(&database, &cancel)?;
                let info = if update {
                    let mut last = Instant::now() - Duration::from_secs(1);
                    online::update_database(&mut store, &cancel, |progress| {
                        if last.elapsed() >= Duration::from_millis(100)
                            || matches!(
                                progress,
                                online::Progress::Finishing | online::Progress::Index(0, ..)
                            )
                        {
                            let _ = sender.try_send(Event::Download(progress));
                            ctx.request_repaint();
                            last = Instant::now();
                        }
                    })?
                } else {
                    store
                        .database_info()?
                        .context("Download a database first")?
                };
                let summary = store.managed_summary()?;
                let warning = (!store.warnings().is_empty()).then(|| store.warnings().join(" · "));
                Ok(Event::Database(
                    Box::new(info),
                    Arc::new(summary),
                    warning,
                    store.database_size()?,
                ))
            }
            Job::Lookup(sha1) => {
                let store = Store::open_cancellable(&database, &cancel)?;
                let result = online::lookup(&store, &sha1, &cancel)?;
                Ok(Event::Lookup(sha1, result))
            }
            Job::SyncCatalogFolder(path) => {
                let mut store = Store::open_cancellable(&database, &cancel)?;
                let intake = sync_references(&mut store, &path, &cancel, &sender, &ctx)?;
                if intake.catalogs == 0 {
                    anyhow::bail!(
                        "No usable DATs in the selected folder. {}",
                        intake
                            .issues
                            .first()
                            .map(|e| e.explanation.as_str())
                            .unwrap_or("Choose a folder containing .dat or .xml files.")
                    );
                }
                Ok(Event::References(Box::new(ReferenceState {
                    references: Arc::new(store.reference_summary(Some(&path))?),
                    intake: Some(intake),
                    warning: None,
                })))
            }
            Job::Scan {
                managed,
                root,
                exclusions,
                dat_folder,
            } => {
                let mut store = Store::open_cancellable(&database, &cancel)?;
                let index = if managed {
                    store
                        .database_info()?
                        .context("Download a database first")?;
                    store.managed_index()?
                } else if let Some(path) = dat_folder {
                    let (intake, warning) =
                        match sync_references(&mut store, &path, &cancel, &sender, &ctx) {
                            Ok(report) => (Some(report), None),
                            Err(error) => {
                                cancel.check()?;
                                if store.catalog_infos(Some(&path))?.is_empty() {
                                    return Err(error);
                                }
                                (
                                    store.catalog_folder_report(&path)?,
                                    Some(format!(
                                        "DAT folder unavailable; using saved references. {error:#}"
                                    )),
                                )
                            }
                        };
                    let index = store.catalog_index(Some(&path))?;
                    sender.send(Event::References(Box::new(ReferenceState {
                        references: Arc::new(index.summary()),
                        intake,
                        warning,
                    })))?;
                    ctx.request_repaint();
                    index
                } else {
                    store.catalog_index(None)?
                };
                let mut last_progress = Instant::now() - Duration::from_secs(1);
                let report = scan_folder(
                    &root,
                    &index,
                    &ScanOptions { exclusions },
                    &cancel,
                    |progress| {
                        if last_progress.elapsed() >= Duration::from_millis(100) {
                            // Progress can be dropped under load; the final result is reliably delivered.
                            let _ = sender.try_send(Event::Progress(progress));
                            ctx.request_repaint();
                            last_progress = Instant::now();
                        }
                    },
                )?;
                if report.cancelled {
                    return Ok(Event::Failed("Scan cancelled".into()));
                }
                cancel.check()?;
                store.save_scan_cancellable(&report.records, &cancel)?;
                let status = format!(
                    "Scan complete · {} files · {:.2} MiB hashed",
                    report.records.len(),
                    report.hashed_bytes as f64 / 1_048_576.0
                );
                let systems = index.collection_systems(&report.records);
                Ok(Event::Scanned(report.records, systems, status))
            }
            Job::SaveSettings(settings) => {
                Store::open_cancellable(&database, &cancel)?.save_settings(&settings)?;
                Ok(Event::SettingsSaved(Box::new(settings)))
            }
            Job::PickPath { kind, dialog } => {
                let path = match kind {
                    PathChoice::Dats | PathChoice::Folder => dialog.pick_folder(),
                };
                Ok(Event::PathPicked(
                    kind,
                    if cancel.is_cancelled() { None } else { path },
                ))
            }
        }
    })();
    let event = result.unwrap_or_else(|error| {
        if settings_job {
            Event::SettingsFailed(format!("{error:#}"))
        } else {
            Event::Failed(format!("{error:#}"))
        }
    });
    let _ = sender.send(event);
    ctx.request_repaint();
}

fn sync_references(
    store: &mut Store,
    path: &std::path::Path,
    cancel: &Cancellation,
    sender: &SyncSender<Event>,
    ctx: &egui::Context,
) -> Result<IntakeReport> {
    let mut last = Instant::now() - Duration::from_secs(1);
    store.sync_catalog_folder(path, cancel, |done, total, path| {
        if last.elapsed() >= Duration::from_millis(100) || done == total {
            let _ = sender.try_send(Event::CatalogProgress(done, total, path.into()));
            ctx.request_repaint();
            last = Instant::now();
        }
    })
}
