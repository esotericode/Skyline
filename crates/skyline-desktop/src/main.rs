#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod controls;
mod jobs;
mod preferences;
mod reveal;
mod theme;
use jobs::*;

use anyhow::{Context, Result};
use eframe::egui::{self, Color32, RichText};
use skyline_core::{
    VERSION,
    catalog_folder::IntakeReport,
    hash::Cancellation,
    model::{FileRecord, Verification},
    online::{self, DatabaseInfo, Suggestion},
    scan::{ScanOptions, ScanProgress, scan_folder},
    settings::{AppSettings, SETTINGS_REVISION},
    store::Store,
    systems::{CollectionSystem, ReferenceSummary, collection_systems, system_family},
    view::{Sort, display_path, format_size, format_utc, query_rows_in_collection_system},
};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

#[derive(PartialEq, Eq)]
enum OnlineAction {
    Configure,
    Lookup,
}

struct Skyline {
    database: PathBuf,
    references: Arc<ReferenceSummary>,
    records: Vec<FileRecord>,
    visible: Vec<usize>,
    duplicates: HashMap<String, usize>,
    search: String,
    status_filter: Option<Verification>,
    collection_system: Option<String>,
    matched_systems: Vec<CollectionSystem>,
    /// Rows hidden from the unfiltered table because they are not ROM files.
    other_files: usize,
    sort: Sort,
    descending: bool,
    selected_row: Option<usize>,
    dat_folder: String,
    intake: Option<IntakeReport>,
    catalog_progress: Option<(usize, usize, PathBuf)>,
    syncing_only: bool,
    root_path: String,
    exclusions: String,
    status: String,
    error: Option<String>,
    progress: Option<ScanProgress>,
    receiver: Option<Receiver<Event>>,
    cancel: Cancellation,
    show_about: bool,
    show_settings: bool,
    managed: bool,
    weekly_updates: bool,
    online_lookup: bool,
    managed_info: Option<DatabaseInfo>,
    database_bytes: u64,
    database_progress: Option<online::Progress>,
    draft_folder: String,
    suggestions: HashMap<String, Option<Suggestion>>,
    next_retry: u64,
    scroll_offset: f32,
    viewport_height: f32,
    scroll_request: Option<f32>,
    settings_loaded: bool,
    last_saved_settings: AppSettings,
    tracked_settings: AppSettings,
    settings_change_at: Option<Instant>,
    settings_save_failed: bool,
    picker_open: bool,
    worker: Option<std::thread::JoinHandle<()>>,
    saving_preferences: bool,
    quit_after_picker: bool,
}

impl Skyline {
    fn new(cc: &eframe::CreationContext<'_>, database: PathBuf) -> Self {
        theme::install(&cc.egui_ctx);
        let mut app = Self::empty(database);
        app.start(Job::Load, &cc.egui_ctx);
        app
    }

    fn empty(database: PathBuf) -> Self {
        Self {
            database,
            references: Arc::default(),
            records: vec![],
            visible: vec![],
            duplicates: HashMap::new(),
            search: String::new(),
            status_filter: None,
            collection_system: None,
            matched_systems: vec![],
            other_files: 0,
            sort: Sort::Name,
            descending: false,
            selected_row: None,
            dat_folder: String::new(),
            intake: None,
            catalog_progress: None,
            syncing_only: false,
            root_path: String::new(),
            exclusions: String::new(),
            status: "Loading local collection…".into(),
            error: None,
            progress: None,
            receiver: None,
            cancel: Cancellation::default(),
            show_about: false,
            show_settings: false,
            managed: false,
            weekly_updates: false,
            online_lookup: false,
            managed_info: None,
            database_bytes: 0,
            database_progress: None,
            draft_folder: String::new(),
            suggestions: HashMap::new(),
            next_retry: 0,
            scroll_offset: 0.0,
            viewport_height: 0.0,
            scroll_request: None,
            settings_loaded: false,
            last_saved_settings: AppSettings::default(),
            tracked_settings: AppSettings::default(),
            settings_change_at: None,
            settings_save_failed: false,
            picker_open: false,
            worker: None,
            saving_preferences: false,
            quit_after_picker: false,
        }
    }

    fn start(&mut self, job: Job, ctx: &egui::Context) {
        if self.receiver.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(16);
        let action = match &job {
            Job::Load => "Opening library…",
            Job::UseDatabase { update: true } => {
                self.next_retry = online::now() + 86400;
                "Checking for database updates…"
            }
            Job::UseDatabase { update: false } => "Opening game database…",
            Job::Lookup(_) => "Looking up a file on Hasheous…",
            Job::Scan { .. } => "Scanning files…",
            Job::SyncCatalogFolder(_) => "Indexing custom catalogs…",
            _ => "Working…",
        };
        self.cancel = Cancellation::default();
        self.receiver = Some(receiver);
        let quiet = matches!(&job, Job::SaveSettings(_));
        self.syncing_only = matches!(&job, Job::SyncCatalogFolder(_));
        self.catalog_progress = None;
        self.saving_preferences = quiet;
        self.picker_open = matches!(&job, Job::PickPath { .. });
        if !quiet {
            self.error = None;
        }
        self.progress = None;
        if !quiet {
            self.status = if self.picker_open {
                "Choose a path in the dialog, or cancel there.".into()
            } else {
                action.into()
            };
        }
        let database = self.database.clone();
        let cancel = self.cancel.clone();
        let ctx = ctx.clone();
        let fallback_sender = sender.clone();
        let fallback_ctx = ctx.clone();
        let result = std::thread::Builder::new().name("skyline-job".into()).spawn(move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(job, database, cancel, sender, ctx))).is_err() {
                let message = "Background worker failed unexpectedly. Reopen or rescan to refresh saved state.".into();
                let _ = fallback_sender.send(if quiet { Event::SettingsFailed(message) } else { Event::Failed(message) });
                fallback_ctx.request_repaint();
            }
        });
        if let Err(error) = result {
            self.error = Some(format!("Could not start background job: {error}"));
            self.status = "Job could not start".into();
            if quiet {
                self.settings_save_failed = true;
            }
            self.finish();
        } else {
            self.worker = result.ok();
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut sync_folder = false;
        let events: Vec<_> = self
            .receiver
            .as_ref()
            .map(|receiver| receiver.try_iter().take(16).collect())
            .unwrap_or_default();
        for event in events {
            match event {
                Event::Download(progress) => self.database_progress = Some(progress),
                Event::Database(info, references, warning, bytes) => {
                    self.database_bytes = bytes;
                    let unchanged = self.managed
                        && self
                            .managed_info
                            .as_ref()
                            .is_some_and(|old| old.sha256 == info.sha256);
                    self.managed = true;
                    self.managed_info = Some(*info);
                    self.references = references;
                    self.intake = None;
                    self.error = warning;
                    self.refresh_system_catalog_counts();
                    self.status = if unchanged {
                        "Game database ready"
                    } else if self.records.is_empty() {
                        "Game database installed"
                    } else {
                        "Game database updated · Rescan to refresh results"
                    }
                    .into();
                    self.finish();
                }
                Event::Lookup(sha1, result) => {
                    self.status = if result.is_some() {
                        "Hasheous suggestion available in file details"
                    } else {
                        "No Hasheous match for this file"
                    }
                    .into();
                    if self.online_lookup {
                        self.suggestions.insert(sha1, result);
                    } else {
                        self.status = "Online lookup disabled".into();
                    }
                    self.finish();
                }
                Event::Progress(progress) => {
                    self.catalog_progress = None;
                    self.progress = Some(progress);
                }
                Event::CatalogProgress(done, total, path) => {
                    self.catalog_progress = Some((done, total, path))
                }
                Event::Loaded(state) => {
                    self.references = state.references;
                    self.intake = state.intake;
                    self.managed_info = state.managed_info;
                    self.database_bytes = state.database_bytes;
                    self.apply_settings(&state.settings);
                    self.last_saved_settings = state.settings;
                    self.tracked_settings = self.current_settings();
                    self.settings_loaded = true;
                    self.error = state.settings_warning;
                    self.set_records(state.records, state.systems);
                    self.status = if self.records.is_empty() {
                        "Ready"
                    } else {
                        "Showing saved results · Scan again to check for changes"
                    }
                    .into();
                    self.finish();
                }
                Event::References(state) => {
                    self.references = state.references;
                    self.intake = state.intake;
                    self.managed = false;
                    if let Some(report) = &self.intake {
                        self.dat_folder = report.folder.to_string_lossy().into_owned();
                        self.draft_folder = display_path(&report.folder).into_owned();
                    }
                    self.error = state.warning;
                    self.refresh_system_catalog_counts();
                    self.status = format!(
                        "{} catalogs ready · variants selected automatically",
                        self.references.catalogs.len()
                    );
                    if self.syncing_only {
                        self.finish();
                    }
                }
                Event::Scanned(records, systems, status) => {
                    self.set_records(records, systems);
                    self.status = status;
                    self.finish();
                }
                Event::Failed(error) => {
                    if self.cancel.is_cancelled() {
                        self.status = "Cancelled · Previous results retained".into();
                    } else {
                        self.error = Some(error);
                        self.status = "Job stopped".into();
                    }
                    self.finish();
                }
                Event::SettingsSaved(settings) => {
                    self.last_saved_settings = *settings;
                    self.finish();
                }
                Event::SettingsFailed(error) => {
                    self.error = Some(format!("Preferences could not be saved: {error}"));
                    self.settings_save_failed = true;
                    self.finish();
                }
                Event::PathPicked(kind, path) => {
                    if let Some(path) = path {
                        let text = path.into_os_string().into_string();
                        match text {
                            Ok(text) => {
                                match kind {
                                    PathChoice::Dats => {
                                        self.draft_folder = text;
                                        sync_folder = true;
                                    }
                                    PathChoice::Folder => self.root_path = text,
                                }
                                self.status = "Path selected · ready when you are".into();
                            }
                            Err(_) => {
                                self.error = Some("This path cannot be represented as UTF-8; enter a supported path.".into());
                                self.status = "Path selection stopped".into();
                            }
                        }
                    } else {
                        self.status = "Path selection cancelled".into();
                    }
                    self.finish();
                }
            }
        }
        if sync_folder && !self.quit_after_picker {
            self.start(
                Job::SyncCatalogFolder(self.draft_folder.clone().into()),
                ctx,
            );
        }
    }

    fn finish(&mut self) {
        self.receiver = None;
        self.database_progress = None;
        self.progress = None;
        self.catalog_progress = None;
        self.picker_open = false;
        // Final events arrive only after the worker's database writes have finished.
        self.worker = None;
        self.saving_preferences = false;
    }

    fn current_settings(&self) -> AppSettings {
        AppSettings {
            revision: SETTINGS_REVISION,
            managed: self.managed,
            weekly_updates: self.weekly_updates,
            online_lookup: self.online_lookup,
            dat_folder: self.dat_folder.clone(),
            dat_path: String::new(),
            root_path: self.root_path.clone(),
            exclusions: self.exclusions.clone(),
            system: String::new(),
            preferred_catalog: None,
            search: self.search.clone(),
            status_filter: self.status_filter.clone(),
            collection_system: self.collection_system.clone(),
            sort: self.sort,
            descending: self.descending,
        }
    }

    fn apply_settings(&mut self, settings: &AppSettings) {
        self.managed = settings.managed;
        self.weekly_updates = settings.weekly_updates;
        self.online_lookup = settings.online_lookup;
        self.draft_folder = display_path(std::path::Path::new(&settings.dat_folder)).into_owned();
        self.dat_folder = settings.dat_folder.clone();
        self.root_path = settings.root_path.clone();
        self.exclusions = settings.exclusions.clone();
        self.search = settings.search.clone();
        self.status_filter = settings.status_filter.clone();
        self.collection_system = settings.collection_system.clone();
        self.sort = settings.sort;
        self.descending = settings.descending;
    }

    fn save_preferences_when_idle(&mut self, ctx: &egui::Context) {
        if !self.settings_loaded || self.quit_after_picker {
            return;
        }
        let current = self.current_settings();
        if current != self.tracked_settings {
            self.tracked_settings = current.clone();
            self.settings_change_at = Some(Instant::now());
            self.settings_save_failed = false;
        }
        if current == self.last_saved_settings
            || self.settings_save_failed
            || self.receiver.is_some()
        {
            return;
        }
        let elapsed = self
            .settings_change_at
            .map_or(Duration::from_millis(500), |at| at.elapsed());
        if elapsed >= Duration::from_millis(500) {
            self.start(Job::SaveSettings(current), ctx);
        } else {
            ctx.request_repaint_after(Duration::from_millis(500) - elapsed);
        }
    }

    fn pick_path(&mut self, kind: PathChoice, ctx: &egui::Context, frame: &eframe::Frame) {
        let dialog = rfd::FileDialog::new().set_parent(frame);
        let dialog = match kind {
            PathChoice::Dats => {
                let dialog = dialog.set_title("Choose your DAT folder");
                if self.draft_folder.is_empty() {
                    dialog
                } else {
                    dialog.set_directory(&self.draft_folder)
                }
            }
            PathChoice::Folder => {
                let dialog = dialog.set_title("Choose a ROM folder");
                if self.root_path.is_empty() {
                    dialog
                } else {
                    dialog.set_directory(&self.root_path)
                }
            }
        };
        self.start(Job::PickPath { kind, dialog }, ctx);
    }

    fn set_records(&mut self, records: Vec<FileRecord>, systems: Vec<CollectionSystem>) {
        self.matched_systems = systems;
        self.other_files = skyline_core::view::other_files(&records);
        if self.collection_system.as_ref().is_some_and(|family| {
            !self
                .matched_systems
                .iter()
                .any(|system| &system.name == family)
        }) {
            self.collection_system = None;
        }
        self.records = records;
        self.selected_row = None;
        self.duplicates.clear();
        for row in &self.records {
            if let Some(hash) = row.digests.as_ref().and_then(|d| d.sha256.as_ref()) {
                *self.duplicates.entry(hash.clone()).or_default() += 1;
            }
        }
        self.filter_rows();
    }

    fn refresh_system_catalog_counts(&mut self) {
        self.matched_systems = collection_systems(&self.records, &self.references);
        if self
            .collection_system
            .as_ref()
            .is_some_and(|name| !self.matched_systems.iter().any(|s| s.name == *name))
        {
            self.collection_system = None;
        }
        self.filter_rows();
    }

    fn filter_rows(&mut self) {
        self.scroll_request = Some(0.0);
        self.visible = query_rows_in_collection_system(
            &self.records,
            &self.search,
            self.status_filter.as_ref(),
            self.collection_system.as_ref().and_then(|name| {
                self.matched_systems
                    .iter()
                    .find(|system| &system.name == name)
            }),
            self.sort,
            self.descending,
        );
        if self
            .selected_row
            .is_some_and(|id| !self.visible.contains(&id))
        {
            self.selected_row = None;
        }
    }

    fn online_action(&self, ui: &mut egui::Ui, sha1: &str) -> Option<OnlineAction> {
        ui.separator();
        ui.strong("Online identification");
        if !self.online_lookup {
            if ui.button("Configure Hasheous…").clicked() {
                return Some(OnlineAction::Configure);
            }
        } else if let Some(result) = self.suggestions.get(sha1) {
            if let Some(suggestion) = result {
                ui.label(
                    RichText::new(&suggestion.title)
                        .strong()
                        .color(theme::ACCENT),
                );
                if let Some(system) = &suggestion.system {
                    ui.label(system);
                }
                if let Some(source) = &suggestion.source {
                    ui.label(source);
                }
                ui.label("Hasheous suggestion only. Local status remains Unknown.");
            } else {
                ui.label("Hasheous found no match.");
            }
        } else {
            ui.label("Share this file’s SHA-1 with Hasheous for a title suggestion.");
            if ui
                .add_enabled(
                    self.receiver.is_none(),
                    egui::Button::new("Look up on Hasheous"),
                )
                .clicked()
            {
                return Some(OnlineAction::Lookup);
            }
        }
        None
    }

    /// Returns a file to show in the file manager when its button was pressed.
    fn details(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        let id = self.selected_row?;
        let mut close = false;
        let mut lookup = None;
        let mut reveal = None;
        egui::SidePanel::right("details")
            .default_width(320.0)
            .width_range(246.0..=(ctx.available_rect().width() - 430.0).clamp(246.0,510.0))
            .frame(theme::panel())
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt(("details",id)).show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.horizontal(|ui|{
                        ui.heading("File details");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                            close = ui.button("Close").clicked();
                        });
                    });
                    let Some(record) = self.records.get(id) else {return;};
                    ui.label(RichText::new(record.display_name()).strong());
                    ui.label(RichText::new(display_path(&record.path)).weak());
                    if let Some(member) = &record.member {
                        ui.label(format!("Inside this ZIP: {member}"));
                    }
                    let label = if record.member.is_some() {
                        "Show ZIP in file manager"
                    } else {
                        "Show in file manager"
                    };
                    if ui.small_button(label).clicked() {
                        reveal = Some(record.path.clone());
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(record.result.status.label())
                            .color(status_color(&record.result.status))
                            .strong(),
                    );
                    ui.label(&record.result.explanation);
                    if let Some(first) = record.result.candidates.first()
                        && !matches!(record.result.status, Verification::Ambiguous)
                    {
                        ui.label(RichText::new(&first.entry.game).strong());
                        ui.label(&first.system);
                    }
                    if record.result.candidates.iter().any(|c| c.entry.quality == skyline_core::model::DumpQuality::Suspect) {
                        ui.colored_label(status_color(&Verification::CrcOnly), "Catalog warning · Suspect dump");
                    }
                    if let Some(sha1)=online::unknown_sha1(record){
                        let action=self.online_action(ui,sha1);
                        if action==Some(OnlineAction::Configure) {self.show_settings=true;}
                        if action==Some(OnlineAction::Lookup) {lookup=Some(sha1.to_owned());}
                    }
                    ui.separator();
                    ui.strong("Format & headers");
                    for note in skyline_core::formats::header_notes(record) { ui.label(note); }
                    if let Some(check) = &record.header_check {
                        ui.add_space(4.0);
                        match &check.actual {
                            Some(_) if check.differences.is_empty() => {
                                ui.label(RichText::new("Header matches the canonical header").color(status_color(&Verification::Exact)));
                            }
                            Some(actual) => {
                                let offsets = check.differences.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
                                ui.label(RichText::new(format!("Header differs from the canonical header at byte {offsets}")).color(status_color(&Verification::CrcOnly)));
                                ui.label("This file's header");
                                ui.monospace(actual);
                            }
                            None => {
                                ui.label(RichText::new("No header in this file; the canonical header is below").color(status_color(&Verification::CrcOnly)));
                            }
                        }
                        ui.label(format!("Canonical header ({})", check.catalog));
                        ui.monospace(&check.expected);
                    }
                    if let Some(size) = record.size {
                        ui.label(format!("{} ({size} bytes)", format_size(size)));
                    }
                    if let Some(digests) = &record.digests {
                        ui.separator();
                        ui.strong("Calculated hashes");
                        for (algorithm, digest) in digests.values() {
                            if let Some(digest) = digest {
                                ui.label(algorithm);
                                ui.monospace(digest);
                            }
                        }
                        if let Some(hash) = &digests.sha256
                            && self.duplicates.get(hash).copied().unwrap_or(0) > 1
                        {
                            ui.label(format!(
                                "Identical content in {} scanned paths",
                                self.duplicates[hash]
                            ));
                        }
                    }
                    if let Some(header) = &record.header {
                        ui.separator();
                        ui.strong("Content without header");
                        ui.label(format!(
                            "{} detected ({} bytes). Calculated digests for {} after it; the file is unchanged.",
                            header.format,
                            header.header_bytes,
                            format_size(header.size)
                        ));
                        for (algorithm, digest) in header.digests.values() {
                            if let Some(digest) = digest {
                                ui.label(algorithm);
                                ui.monospace(digest);
                            }
                        }
                    }
                    for (heading, candidates) in [
                        ("Matching references", &record.result.candidates),
                        ("Rejected partial evidence", &record.result.rejected),
                    ] {
                        if candidates.is_empty() {
                            continue;
                        }
                        ui.separator();
                        ui.strong(heading);
                        for candidate in candidates {
                            ui.label(RichText::new(&candidate.entry.game).strong());
                            ui.label(format!("Catalog filename: {}", candidate.entry.filename));
                            ui.label(format!(
                                "{} · {} · {}",
                                candidate.system, candidate.catalog_name, candidate.catalog_version
                            ));
                            if let Some(header) = &candidate.entry.reference_header { ui.label("Catalog header metadata"); ui.monospace(header); }
                            ui.label(format!(
                                "Dump flag: {:?} ({})",
                                candidate.entry.quality,
                                if candidate.entry.raw_status.is_empty() {
                                    "unspecified"
                                } else {
                                    &candidate.entry.raw_status
                                }
                            ));
                            ui.label(format!(
                                "Expected size: {}; set members: {}",
                                candidate
                                    .entry
                                    .size
                                    .map_or("not supplied".into(), |size| format!("{size} bytes")),
                                candidate.entry.group_members
                            ));
                            ui.label(format!(
                                "Checked: {}",
                                candidate.checked_algorithms.join(", ")
                            ));
                            if !candidate.entry.unsupported_algorithms.is_empty() {
                                ui.label(format!(
                                    "Unsupported reference attributes: {}",
                                    candidate.entry.unsupported_algorithms.join(", ")
                                ));
                            }
                            for (algorithm, digest) in candidate.entry.digests.values() {
                                if let Some(digest) = digest {
                                    ui.label(format!("Expected {algorithm}"));
                                    ui.monospace(digest);
                                }
                            }
                            for failure in &candidate.failures {
                                ui.colored_label(Color32::from_rgb(255, 170, 140), failure);
                            }
                            ui.label("Snapshot SHA-256");
                            ui.monospace(&candidate.catalog_sha256);
                            if let Some(catalog) = self.references.catalogs.iter().find(|catalog| {
                                catalog.provenance.snapshot_sha256 == candidate.catalog_sha256
                                    && catalog.provenance.system == candidate.system
                            }) {
                                ui.label(&catalog.provenance.provider);
                                ui.label(format!(
                                    "Origin: {}",
                                    display_path(&catalog.provenance.origin)
                                ));
                                ui.label(format!(
                                    "Imported: {}",
                                    format_utc(catalog.provenance.imported_unix_seconds)
                                ));
                                ui.label(format!(
                                    "License: {}",
                                    catalog
                                        .provenance
                                        .license_reference
                                        .as_deref()
                                        .unwrap_or("not established by this local import")
                                ));
                            }
                            ui.add_space(12.0);
                        }
                    }
                });
            });
        if let Some(hash) = lookup {
            self.start(Job::Lookup(hash), ctx);
        }
        if close {
            self.selected_row = None;
        }
        reveal
    }

    /// Arrow/Page/Home/End move the row selection when no text field or popup has the keys.
    fn keyboard_navigation(&mut self, ctx: &egui::Context) {
        if self.show_settings
            || self.show_about
            || self.visible.is_empty()
            || ctx.wants_keyboard_input()
            || ctx.is_popup_open()
        {
            return;
        }
        let page = ((self.viewport_height / ROW_HEIGHT) as isize - 1).max(1);
        let step = ctx.input(|input| {
            use egui::Key;
            let last = self.visible.len() as isize;
            [
                (Key::ArrowDown, 1),
                (Key::ArrowUp, -1),
                (Key::PageDown, page),
                (Key::PageUp, -page),
                (Key::End, last),
                (Key::Home, -last),
            ]
            .into_iter()
            .filter(|(key, _)| input.key_pressed(*key))
            .map(|(_, step)| step)
            .sum::<isize>()
        });
        if step == 0 {
            return;
        }
        let current = self
            .selected_row
            .and_then(|id| self.visible.iter().position(|&row| row == id));
        let position = match current {
            Some(position) => (position as isize + step).clamp(0, self.visible.len() as isize - 1),
            None if ctx.input(|i| i.key_pressed(egui::Key::End)) => self.visible.len() as isize - 1,
            None if ctx.input(|i| i.key_pressed(egui::Key::Home)) => 0,
            None if step > 0 => 0,
            None => self.visible.len() as isize - 1,
        } as usize;
        self.selected_row = Some(self.visible[position]);
        let top = position as f32 * ROW_HEIGHT;
        if top < self.scroll_offset {
            self.scroll_request = Some(top);
        } else if top + ROW_HEIGHT > self.scroll_offset + self.viewport_height {
            self.scroll_request = Some(top + ROW_HEIGHT - self.viewport_height);
        }
    }

    fn collection(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.keyboard_navigation(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(18).fill(theme::BASE))
            .show(ctx, |ui| {
                if self.records.is_empty() {
                    self.welcome(ui, frame);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.heading("Collection");
                    ui.label(
                        RichText::new(format!("{} files", self.visible.len())).color(theme::MUTED),
                    );
                    if (!self.search.is_empty()
                        || self.status_filter.is_some()
                        || self.collection_system.is_some())
                        && ui.link("Clear filters").clicked()
                    {
                        self.search.clear();
                        self.status_filter = None;
                        self.collection_system = None;
                        self.filter_rows();
                    }
                });
                ui.horizontal(|ui| {
                    if !self.settings_loaded && self.receiver.is_some() {
                        ui.disable();
                    }

                    let mut changed = false;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("verification")
                            .selected_text(
                                self.status_filter
                                    .as_ref()
                                    .map_or("All results", Verification::label),
                            )
                            .show_ui(ui, |ui| {
                                changed |= ui
                                    .selectable_value(&mut self.status_filter, None, "All results")
                                    .changed();
                                for status in STATUSES {
                                    let label = status.label();
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.status_filter,
                                            Some(status),
                                            label,
                                        )
                                        .changed();
                                }
                            });
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Search files, systems or catalog titles")
                                    .desired_width(ui.available_width()),
                            )
                            .changed();
                    });
                    if changed {
                        self.filter_rows();
                    }
                });
                ui.add_space(6.0);
                let columns = Columns::new(ui.available_width());
                self.table_header(ui, &columns);
                if self.visible.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No files match these filters.").weak());
                        if ui.button("Clear filters").clicked() {
                            self.search.clear();
                            self.status_filter = None;
                            self.collection_system = None;
                            self.filter_rows();
                        }
                    });
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if let Some(offset) = self.scroll_request.take() {
                    area = area.vertical_scroll_offset(offset);
                }
                let output = area.show_rows(ui, ROW_HEIGHT, self.visible.len(), |ui, range| {
                    for position in range {
                        let id = self.visible[position];
                        match self.table_row(ui, &columns, id, position % 2 == 1) {
                            Some(RowAction::Select) => self.selected_row = Some(id),
                            Some(RowAction::Reveal) => {
                                self.selected_row = Some(id);
                                self.reveal_file(self.records[id].path.clone());
                            }
                            Some(RowAction::CopyPath) => {
                                self.selected_row = Some(id);
                                ui.ctx()
                                    .copy_text(display_path(&self.records[id].path).into_owned());
                                self.status = "File path copied".into();
                            }
                            None => {}
                        }
                    }
                });
                self.scroll_offset = output.state.offset.y;
                self.viewport_height = output.inner_rect.height();
            });
    }

    fn table_header(&mut self, ui: &mut egui::Ui, columns: &Columns) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(columns.width, HEADER_HEIGHT),
            egui::Sense::hover(),
        );
        let visuals = ui.visuals().clone();
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            visuals.widgets.noninteractive.bg_stroke,
        );
        for (index, (title, sort)) in [
            ("Status", Some(Sort::Status)),
            ("File", Some(Sort::Name)),
            ("System / catalog match", None),
            ("Size", Some(Sort::Size)),
        ]
        .into_iter()
        .enumerate()
        {
            let cell = columns.cell(rect, index);
            if cell.width() <= 0.0 {
                continue;
            }
            let active = sort.is_some_and(|sort| sort == self.sort);
            let mut color = visuals.weak_text_color();
            if let Some(sort) = sort {
                let response = ui
                    .interact(cell, ui.id().with(("sort", index)), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.hovered() || active {
                    color = visuals.strong_text_color();
                }
                if response.clicked() {
                    if self.sort == sort {
                        self.descending = !self.descending;
                    } else {
                        self.sort = sort;
                        self.descending = false;
                    }
                    self.filter_rows();
                }
            }
            let text = paint_cell(
                ui,
                cell,
                RichText::new(title).strong().color(color),
                index == 3,
            );
            if active && let Some(text) = text {
                // Default fonts lack arrow glyphs, so the sort direction is painted.
                let x = if index == 3 {
                    text.left() - 12.0
                } else {
                    text.right() + 6.0
                };
                let (tip, base) = if self.descending {
                    (4.0, -3.0)
                } else {
                    (-4.0, 3.0)
                };
                let y = text.center().y;
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(x, y + base),
                        egui::pos2(x + 8.0, y + base),
                        egui::pos2(x + 4.0, y + tip),
                    ],
                    color,
                    egui::Stroke::NONE,
                ));
            }
        }
    }

    fn table_row(
        &self,
        ui: &mut egui::Ui,
        columns: &Columns,
        id: usize,
        stripe: bool,
    ) -> Option<RowAction> {
        let record = &self.records[id];
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(columns.width, ROW_HEIGHT), egui::Sense::CLICK);
        let selected = self.selected_row == Some(id);
        let visuals = ui.visuals();
        let fill = if selected {
            visuals.selection.bg_fill
        } else if response.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else if stripe {
            visuals.faint_bg_color
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 3.0, fill);
        let status = &record.result.status;
        let status_cell = columns.cell(rect, 0);
        ui.painter().circle_filled(
            egui::pos2(status_cell.left() + 4.0, status_cell.center().y),
            4.0,
            status_color(status),
        );
        // Tinted text loses contrast on the selection fill; the dot keeps the color cue.
        let strong = if selected {
            visuals.selection.stroke.color
        } else {
            visuals.strong_text_color()
        };
        paint_cell(
            ui,
            status_cell.with_min_x(status_cell.left() + 14.0),
            RichText::new(status.label()).color(if selected {
                strong
            } else {
                status_color(status)
            }),
            false,
        );
        paint_cell(
            ui,
            columns.cell(rect, 1),
            RichText::new(record.display_name()).color(strong),
            false,
        );
        let matched = match record.result.candidates.as_slice() {
            [] => online::unknown_sha1(record)
                .filter(|_| self.online_lookup)
                .and_then(|sha1| self.suggestions.get(sha1)?.as_ref())
                .map_or_else(
                    || RichText::new("—").weak(),
                    |info| RichText::new(format!("Suggested · {}", info.title)).color(theme::MUTED),
                ),
            _ if *status == Verification::Ambiguous => RichText::new(format!(
                "{} candidates · inspect details",
                record.result.candidates.len()
            ))
            .color(status_color(status)),
            [first, ..] => RichText::new(format!(
                "{} · {}",
                system_family(&first.system),
                first.entry.game
            )),
        };
        paint_cell(ui, columns.cell(rect, 2), matched, false);
        let size = record.size.map_or("—".into(), format_size);
        paint_cell(ui, columns.cell(rect, 3), RichText::new(size).weak(), true);
        let systems = record
            .result
            .candidates
            .iter()
            .map(|candidate| system_family(&candidate.system))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ");
        let label = format!(
            "{} · {} · {}",
            record.display_name(),
            status.label(),
            systems
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &label)
        });
        let mut action = None;
        // Right-click: the row is selected and its file can be shown or its path copied.
        response.context_menu(|ui| {
            action = Some(RowAction::Select);
            let reveal = if record.member.is_some() {
                "Show ZIP in file manager"
            } else {
                "Show in file manager"
            };
            if ui.button(reveal).clicked() {
                action = Some(RowAction::Reveal);
                ui.close();
            }
            if ui.button("Copy file path").clicked() {
                action = Some(RowAction::CopyPath);
                ui.close();
            }
        });
        let response = response.on_hover_text_at_pointer(display_path(&record.path));
        if response.clicked() {
            action = Some(RowAction::Select);
        }
        action
    }

    /// Opens the platform file manager at `path` (a file, or the ZIP holding a member).
    fn reveal_file(&mut self, path: PathBuf) {
        match reveal::reveal(path) {
            Ok(()) => self.status = "Opening the file manager…".into(),
            Err(error) => self.error = Some(format!("Could not show the file: {error}")),
        }
    }
}

/// What a click or the context menu asked of a table row.
enum RowAction {
    Select,
    Reveal,
    CopyPath,
}

const ROW_HEIGHT: f32 = 36.0;
const HEADER_HEIGHT: f32 = 34.0;
const CELL_PADDING: f32 = 8.0;
const STATUSES: [Verification; 7] = [
    Verification::Exact,
    Verification::CrcOnly,
    Verification::Ambiguous,
    Verification::Unknown,
    Verification::ReadError,
    Verification::Unsupported,
    Verification::Other,
];

/// Status text always accompanies the color; the color only speeds up scanning.
fn status_color(status: &Verification) -> Color32 {
    match status {
        Verification::Exact => Color32::from_rgb(110, 205, 150),
        Verification::CrcOnly => Color32::from_rgb(226, 190, 104),
        Verification::Ambiguous => Color32::from_rgb(196, 160, 236),
        Verification::Unknown => Color32::from_rgb(160, 170, 184),
        Verification::ReadError => Color32::from_rgb(244, 136, 120),
        Verification::Unsupported => Color32::from_rgb(132, 142, 156),
        Verification::Other => Color32::from_rgb(112, 120, 132),
    }
}

/// Fixed status/size columns; file and catalog match share the remaining width. Narrow
/// panels (small windows, 125–150% display scaling) drop the catalog column, which the
/// details panel repeats.
struct Columns {
    width: f32,
    edges: [f32; 5],
}

impl Columns {
    fn new(width: f32) -> Self {
        let status = 176.0_f32.min(width * 0.46);
        let size = if width >= 400.0 { 94.0 } else { 0.0 };
        let flexible = (width - status - size).max(0.0);
        let file = if width >= 626.0 {
            flexible * 0.55
        } else {
            flexible
        };
        let edges = [
            0.0,
            status,
            status + file,
            status + flexible,
            status + flexible + size,
        ];
        Self {
            width: edges[4].max(width),
            edges,
        }
    }

    fn cell(&self, row: egui::Rect, index: usize) -> egui::Rect {
        egui::Rect::from_x_y_ranges(
            row.left() + self.edges[index] + CELL_PADDING
                ..=row.left() + self.edges[index + 1] - CELL_PADDING,
            row.y_range(),
        )
    }
}

/// Single-line text, truncated with an ellipsis to fit the cell. Returns the text bounds.
fn paint_cell(
    ui: &egui::Ui,
    cell: egui::Rect,
    text: RichText,
    right_align: bool,
) -> Option<egui::Rect> {
    if cell.width() < 1.0 {
        return None;
    }
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        cell.width().max(0.0),
        egui::TextStyle::Body,
    );
    let x = if right_align {
        cell.right() - galley.size().x
    } else {
        cell.left()
    };
    let pos = egui::pos2(x, cell.center().y - galley.size().y / 2.0);
    let bounds = egui::Rect::from_min_size(pos, galley.size());
    ui.painter()
        .with_clip_rect(cell.intersect(ui.clip_rect()))
        .galley(pos, galley, ui.visuals().text_color());
    Some(bounds)
}

impl eframe::App for Skyline {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll(ctx);
        if self.receiver.is_some()
            && self.settings_loaded
            && !self.show_settings
            && !self.show_about
            && !self.picker_open
            && !self.saving_preferences
            && !ctx.wants_keyboard_input()
            && !ctx.is_popup_open()
            && ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.cancel.cancel();
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            self.cancel.cancel();
            if self.picker_open {
                // rfd keeps the parent's raw native handles. Keep the window alive
                // until the dialog returns, then honor the user's quit request.
                self.quit_after_picker = true;
                self.status = "Close the file dialog to finish quitting Skyline.".into();
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if self.quit_after_picker && !self.picker_open {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.controls(ctx, frame);
        self.settings_window(ctx, frame);
        if let Some(path) = self.details(ctx) {
            self.reveal_file(path);
        }
        self.collection(ctx, frame);
        egui::Window::new("About Skyline").open(&mut self.show_about).resizable(false).show(ctx, |ui| {
            ui.heading(format!("Skyline {VERSION}"));
            ui.label("ROM manager · Local verification with optional online services");
            ui.label("Read-only prototype for loose and zipped ROMs. File organization is not implemented yet.");
            ui.label(format!("Local database: {}", self.database.display()));
            ui.label("Application license: pending owner selection.");
        });
        self.save_preferences_when_idle(ctx);
        self.schedule_update(ctx);
        // eframe repaints on input and worker notifications. No continuous idle repaint loop.
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel.cancel();
        self.receiver = None;
        // An older debounced save must finish before the final snapshot is written.
        // Dropping the receiver above also unblocks its terminal event send.
        if self.settings_loaded
            && (self.saving_preferences || self.current_settings() != self.last_saved_settings)
        {
            let settings = self.current_settings();
            let database = self.database.clone();
            // Rendering is finished. Flush the last edit on a worker, including edits
            // made during a job or inside the debounce window, then wait for its receipt.
            // A cancelled catalog job may still hold the SQLite writer lock.
            let pending = self.worker.take();
            let result = preferences::flush(database, settings, pending);
            if let Err(error) = result {
                report_error(&format!(
                    "Skyline could not save your latest preferences.\n\n{error:#}"
                ));
            }
        }
    }
}

fn database_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("SKYLINE_DATA_DIR") {
        return Ok(PathBuf::from(path).join("skyline.sqlite3"));
    }
    #[cfg(windows)]
    let base = PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .context("LOCALAPPDATA is unavailable; set SKYLINE_DATA_DIR")?,
    );
    #[cfg(not(windows))]
    let base = if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(path)
    } else {
        PathBuf::from(
            std::env::var_os("HOME").context("HOME is unavailable; set SKYLINE_DATA_DIR")?,
        )
        .join(".local/share")
    };
    Ok(base.join("Skyline").join("skyline.sqlite3"))
}

fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        println!("Skyline {VERSION}");
        return;
    }
    if let Err(error) = run() {
        report_error(&format!("Skyline could not start.\n\n{error:#}"));
        std::process::exit(1);
    }
}

/// Release builds on Windows have no console, so stderr alone would make a failed start
/// (for example, no usable OpenGL driver) look like the app never launched.
fn report_error(message: &str) {
    eprintln!("{message}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let text = wide(message);
        let title = wide("Skyline");
        // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn run() -> Result<()> {
    let database = database_path()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Skyline {VERSION}"))
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Skyline",
        options,
        Box::new(move |cc| Ok(Box::new(Skyline::new(cc, database)))),
    )
    .map_err(|error| anyhow::anyhow!("Desktop startup failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filtering_hides_details_but_never_discards_a_visible_selection() {
        let mut app = Skyline::empty("unused".into());
        let record: FileRecord = serde_json::from_str(
            r#"{
            "path":"private.zip","member":"Game.gba","size":2,"digests":null,
            "result":{"status":"Unknown","candidates":[],"rejected":[],"explanation":"test"}
        }"#,
        )
        .unwrap();
        app.set_records(vec![record], vec![]);
        app.selected_row = Some(0);
        app.search = "game.gba".into();
        app.filter_rows();
        assert_eq!(app.selected_row, Some(0));
        app.status_filter = Some(Verification::Exact);
        app.filter_rows();
        assert!(app.visible.is_empty() && app.selected_row.is_none());
    }

    #[test]
    fn weekly_option_never_contacts_a_provider_on_a_custom_source() {
        let mut app = Skyline::empty("unused".into());
        app.settings_loaded = true;
        app.managed_info = Some(
            serde_json::from_str(
                r#"{
          "release":"fixture","url":"","sha256":"","bytes":1,
          "installed":1,"checked":1,"catalogs":1,"entries":2
        }"#,
            )
            .unwrap(),
        );
        app.managed = true;
        app.schedule_update(&egui::Context::default());
        assert!(app.receiver.is_none());
        app.weekly_updates = true;
        app.managed = false;
        app.schedule_update(&egui::Context::default());
        assert!(app.receiver.is_none());
    }
}
