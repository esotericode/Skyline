use super::*;
use egui::{Align, Button, Frame, Layout, Margin, ScrollArea, TextEdit, Ui};
use theme::{ACCENT, MUTED, RULE, SURFACE, primary};

fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut value = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            value.push(',');
        }
        value.push(ch);
    }
    value
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(12.)
            .strong()
            .color(MUTED)
            .extra_letter_spacing(1.3),
    );
}

fn remaining(checked: u64, retry: u64, now: u64) -> u64 {
    checked
        .saturating_add(online::WEEK)
        .max(retry)
        .saturating_sub(now)
}

impl Skyline {
    pub(super) fn schedule_update(&mut self, ctx: &egui::Context) {
        if !self.settings_loaded
            || !self.managed
            || !self.weekly_updates
            || self.quit_after_picker
            || self.receiver.is_some()
            || self.show_settings
            || self.show_about
        {
            return;
        }
        if let Some(info) = &self.managed_info {
            let wait = remaining(info.checked, self.next_retry, online::now());
            if wait == 0 {
                self.start(Job::UseDatabase { update: true }, ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs(wait.min(3600)));
            }
        }
    }

    pub(super) fn controls(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(20, 13)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    theme::brand(ui);
                    ui.label(RichText::new("Skyline").size(25.).strong());
                    ui.label(RichText::new(format!("v{VERSION}")).small().color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(self.settings_loaded, Button::new("Settings"))
                            .clicked()
                        {
                            self.show_settings = true;
                        }
                        if ui.button("About").clicked() {
                            self.show_about = true;
                        }
                        ui.add_space(6.);
                        ui.label(RichText::new("Read-only scans").small().color(MUTED));
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(18, 8)),
            )
            .show(ctx, |ui| {
                self.activity(ui);
            });
        egui::SidePanel::left("sources")
            .default_width(266.)
            .width_range(240.0..=326.0)
            .frame(theme::panel())
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.settings_loaded {
                            ui.disable();
                        }
                        let idle = self.receiver.is_none();
                        caption(ui, "ROM FOLDER");
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 79.).max(80.);
                            ui.add_enabled(
                                idle,
                                TextEdit::singleline(&mut self.root_path)
                                    .desired_width(width - 10.)
                                    .hint_text("Folder path"),
                            )
                            .on_hover_text(&self.root_path);
                            if ui.add_enabled(idle, Button::new("Browse")).clicked() {
                                self.pick_path(PathChoice::Folder, ctx, frame);
                            }
                        });
                        ui.collapsing("Scan options", |ui| {
                            ui.label("Skip these relative paths, one per line");
                            ui.add_enabled(
                                idle,
                                TextEdit::multiline(&mut self.exclusions)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Backups\nUnsorted"),
                            );
                        });
                        let label = if self.references.catalogs.is_empty() {
                            "Scan files"
                        } else {
                            "Scan and verify"
                        };
                        if ui
                            .add_enabled(
                                idle && !self.root_path.trim().is_empty(),
                                primary(label, ui.available_width()),
                            )
                            .clicked()
                        {
                            self.scan(ctx);
                        }
                        ui.add_space(8.);
                        ui.separator();
                        ui.add_space(6.);
                        caption(ui, "GAME DATABASE");
                        if self.references.catalogs.is_empty() {
                            ui.label("No catalogs loaded");
                        } else {
                            let source = if self.managed {
                                "No-Intro"
                            } else if self.dat_folder.is_empty() {
                                "Local catalogs"
                            } else {
                                "Custom folder"
                            };
                            ui.label(RichText::new(source).strong().color(ACCENT));
                            ui.label(format!(
                                "{} catalogs · {} entries",
                                self.references.catalogs.len(),
                                count(self.references.catalogs.iter().map(|c| c.entry_count).sum())
                            ));
                            if let Some(report) = &self.intake
                                && !report.issues.is_empty()
                            {
                                ui.colored_label(
                                    Color32::from_rgb(250, 195, 105),
                                    format!(
                                        "{} import issues",
                                        report.issues.len() + report.omitted_issues
                                    ),
                                );
                            }
                        }
                        if ui.link("Manage database").clicked() {
                            self.show_settings = true;
                        }
                        ui.add_space(8.);
                        ui.separator();
                        ui.add_space(6.);
                        caption(ui, "SYSTEMS");
                        let mut changed = ui
                            .selectable_value(&mut self.collection_system, None, "All systems")
                            .changed();
                        for system in &self.matched_systems {
                            let title = format!("{}   {}", system.name, count(system.rows.len()));
                            let row = ui.selectable_value(
                                &mut self.collection_system,
                                Some(system.name.clone()),
                                title,
                            );
                            changed |= row.changed();
                            row.on_hover_text(format!(
                                "{} matched · {} suggested by extension · {} catalogs available",
                                system.matched_files,
                                system.suggested_files,
                                system.available_catalogs
                            ));
                            if system.available_catalogs == 0 && system.suggested_files > 0 {
                                ui.label(
                                    RichText::new("Extension hint only · No catalog")
                                        .small()
                                        .weak(),
                                );
                            }
                        }
                        if self.matched_systems.is_empty() {
                            ui.label(RichText::new("Systems appear here after a scan.").weak());
                        }
                        if changed {
                            self.filter_rows();
                        }
                    });
            });
    }

    fn scan(&mut self, ctx: &egui::Context) {
        self.start(
            Job::Scan {
                managed: self.managed,
                root: self.root_path.trim().into(),
                exclusions: self
                    .exclusions
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(Into::into)
                    .collect(),
                dat_folder: (!self.dat_folder.is_empty()).then(|| self.dat_folder.clone().into()),
            },
            ctx,
        );
    }

    fn activity(&mut self, ui: &mut Ui) {
        let busy = self.receiver.is_some() && !self.saving_preferences;
        ui.horizontal(|ui| {
            if busy {
                ui.spinner();
                if !self.picker_open && self.settings_loaded && ui.button("Cancel").clicked() {
                    self.cancel.cancel();
                }
            }
            let status = if busy && self.cancel.is_cancelled() {
                "Cancelling…".to_owned()
            } else if let Some(p) = &self.database_progress {
                match p {
                    online::Progress::Checking => "Checking Fresh1G1R releases…".into(),
                    online::Progress::Download(done, total) => format!(
                        "Downloading No-Intro · {} of {}",
                        format_size(*done),
                        format_size(*total)
                    ),
                    online::Progress::Index(i, n, name) => {
                        format!("Indexing {} of {} · {name}", i + 1, n)
                    }
                    online::Progress::Finishing => {
                        "Building search indexes and saving the database…".into()
                    }
                }
            } else if let Some((done, total, path)) = &self.catalog_progress {
                format!("Indexing {done}/{total} · {}", display_path(path))
            } else if let Some(p) = &self.progress {
                format!(
                    "{} files · {} hashed · {}",
                    p.completed_files,
                    format_size(p.hashed_bytes),
                    display_path(&p.path)
                )
            } else {
                self.status.clone()
            };
            let extra = if !busy && !self.records.is_empty() {
                let other = if self.status_filter.is_none() && self.other_files > 0 {
                    format!(" · {} other files hidden", count(self.other_files))
                } else {
                    String::new()
                };
                format!(
                    "{} of {} files{other}",
                    count(self.visible.len()),
                    count(self.records.len())
                )
            } else {
                String::new()
            };
            ui.columns(1, |cols| {
                let ui = &mut cols[0];
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(&status).color(MUTED)).truncate())
                        .on_hover_text(&status);
                    if !extra.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.small(extra);
                        });
                    }
                });
            });
        });
        let fraction = match &self.database_progress {
            Some(online::Progress::Download(n, d)) => Some(*n as f32 / *d as f32),
            Some(online::Progress::Index(n, d, _)) => Some(*n as f32 / *d as f32),
            _ => None,
        };
        if let Some(fraction) = fraction {
            ui.add(
                egui::ProgressBar::new(fraction)
                    .fill(ACCENT)
                    .desired_height(5.),
            );
        }
        if let Some(error) = self.error.clone() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Dismiss").clicked() {
                    self.error = None;
                }
                ui.colored_label(Color32::from_rgb(255, 173, 142), error);
                if !self.settings_loaded && ui.button("Retry").clicked() {
                    self.start(Job::Load, ui.ctx());
                }
            });
        }
    }

    pub(super) fn welcome(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let available = ui.available_height();
        ui.vertical_centered(|ui| {
            ui.add_space(((available - 328.) * 0.42).max(0.));
            theme::city(ui);
            ui.add_space(15.);
            let busy = self.receiver.is_some() && !self.saving_preferences;
            let has_data = !self.references.catalogs.is_empty();
            let needs_path = self.root_path.trim().is_empty();
            let (title, body) = if !self.settings_loaded {
                (
                    "Opening your library",
                    "Your saved results and settings are stored locally.",
                )
            } else if self.database_progress.is_some() {
                (
                    "Updating the game database",
                    "You can browse your library while the update runs.",
                )
            } else if !has_data {
                (
                    "Identify your ROMs",
                    "Get the full No-Intro catalog for offline verification.",
                )
            } else if needs_path {
                (
                    "Choose your ROM folder",
                    "Skyline checks loose ROMs and files inside ZIP archives.",
                )
            } else {
                (
                    "Ready to scan",
                    "Skyline checks every file against your local catalogs.",
                )
            };
            ui.label(RichText::new(title).size(28.).strong());
            ui.label(RichText::new(body).size(16.).color(MUTED));
            ui.add_space(12.);
            if !busy && self.settings_loaded {
                if self.saving_preferences {
                    ui.disable();
                }
                if !has_data {
                    if ui.add(primary("Download game database", 226.)).clicked() {
                        self.start(Job::UseDatabase { update: true }, ui.ctx());
                    }
                    ui.label(
                        RichText::new("About 100 MB from Fresh1G1R on GitHub")
                            .small()
                            .color(MUTED),
                    );
                    if ui.link("Use a custom DAT folder").clicked() {
                        self.pick_path(PathChoice::Dats, ui.ctx(), frame);
                    }
                } else if needs_path {
                    if ui.add(primary("Choose ROM folder", 194.)).clicked() {
                        self.pick_path(PathChoice::Folder, ui.ctx(), frame);
                    }
                } else if ui.add(primary("Scan and verify", 184.)).clicked() {
                    self.scan(ui.ctx());
                }
            }
        });
    }

    pub(super) fn settings_window(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.show_settings {
            return;
        }
        let mut close = false;
        let height = (ctx.content_rect().height() - 68.).min(676.);
        let area =
            egui::Modal::default_area("settings".into()).default_size(egui::vec2(562., height));
        let dialog = egui::Modal::new("settings".into())
            .area(area)
            .frame(
                Frame::new()
                    .inner_margin(24)
                    .corner_radius(12)
                    .fill(SURFACE)
                    .stroke((1.0_f32, RULE)),
            )
            .show(ctx, |ui| {
                ui.set_width(514.);
                ui.set_max_height(height - 48.);
                ui.horizontal(|ui| {
                    ui.heading("Settings");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui.button("Done").clicked();
                    });
                });
                ui.add_space(4.);
                ScrollArea::vertical()
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .max_height(height - 94.)
                    .show(ui, |ui| {
                        close |= self.settings_content(ui, ctx, frame);
                    });
            });
        if close || dialog.should_close() {
            self.show_settings = false;
        }
    }
    fn settings_content(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        frame: &eframe::Frame,
    ) -> bool {
        let idle = self.receiver.is_none();
        let mut close = false;
        ui.set_width(500.);
        caption(ui, "GAME DATABASE");
        ui.label(RichText::new("No-Intro  ·  Original collection").strong());
        ui.label("The unfiltered catalog comes from Fresh1G1R on GitHub. Scans use the local copy and work offline.");
        if let Some(info) = &self.managed_info {
            ui.label(
                RichText::new(format!(
                    "{} entries  ·  {} catalogs  ·  {} download",
                    count(info.entries),
                    info.catalogs,
                    format_size(info.bytes)
                ))
                .color(ACCENT),
            );
            ui.small(format!(
                "Updated {}   ·   Checked {}",
                format_utc(info.installed),
                format_utc(info.checked)
            ));
            ui.small(format!(
                "Local storage including all catalogs and scans · {}",
                format_size(self.database_bytes)
            ));
            ui.collapsing("Release details", |ui| {
                ui.label(&info.release);
                ui.label(&info.url);
                ui.label("Archive SHA-256");
                ui.monospace(&info.sha256);
            });
        } else {
            ui.label(RichText::new("About 100 MB to download and 650 MiB installed. Allow extra space during updates.").weak());
        }
        ui.horizontal(|ui| {
            let action = if self.managed_info.is_none() {
                "Download game database"
            } else if !self.managed {
                "Update and use No-Intro"
            } else {
                "Check for updates"
            };
            if ui.add_enabled(idle, primary(action, 160.)).clicked() {
                self.start(Job::UseDatabase { update: true }, ctx);
                close = true;
            }
            if !self.managed
                && self.managed_info.is_some()
                && ui
                    .add_enabled(idle, Button::new("Use saved database"))
                    .clicked()
            {
                self.start(Job::UseDatabase { update: false }, ctx);
                close = true;
            }
        });
        ui.checkbox(&mut self.weekly_updates, "Check and install updates weekly");
        ui.label(
            RichText::new("Runs while Skyline is open and No-Intro is active.")
                .small()
                .weak(),
        );
        ui.add_space(4.);
        ui.separator();
        caption(ui, "ONLINE IDENTIFICATION");
        if ui
            .checkbox(&mut self.online_lookup, "Enable Hasheous for unknown files")
            .changed()
            && !self.online_lookup
        {
            self.suggestions.clear();
        }
        ui.label(RichText::new("Only a lookup you request sends the selected file’s SHA-1. This can reveal the title. Files and paths stay private.").weak());
        ui.separator();
        caption(ui, "CUSTOM DAT FOLDER");
        ui.label(if !self.managed && !self.dat_folder.is_empty() {
            "Active for scans. Refresh to reindex this folder."
        } else {
            "Use your own catalogs in place of No-Intro."
        });
        ui.add_enabled(
            idle,
            TextEdit::singleline(&mut self.draft_folder)
                .hint_text("DAT folder path")
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(idle, Button::new("Choose DAT folder…"))
                .clicked()
            {
                self.pick_path(PathChoice::Dats, ctx, frame);
                close = true;
            }
            let action = if !self.managed
                && display_path(std::path::Path::new(&self.dat_folder)) == self.draft_folder
            {
                "Refresh"
            } else {
                "Use folder"
            };
            if ui
                .add_enabled(
                    idle && !self.draft_folder.trim().is_empty(),
                    Button::new(action),
                )
                .clicked()
            {
                self.start(Job::SyncCatalogFolder(self.draft_folder.trim().into()), ctx);
                close = true;
            }
        });
        ui.collapsing("Active catalog details", |ui| {
            if let Some(report) = &self.intake {
                ui.label(format!(
                    "{} files · {} parsed · {} cached · {} retained",
                    report.discovered, report.parsed, report.cached, report.retained
                ));
                for issue in &report.issues {
                    ui.label(format!(
                        "{} · {}",
                        display_path(&issue.path),
                        issue.explanation
                    ));
                }
                if report.omitted_issues > 0 {
                    ui.label(format!("{} additional issues", report.omitted_issues));
                }
            }
            for c in &self.references.catalogs {
                ui.label(format!("{} · {}", c.name, c.version));
            }
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weekly_check_waits_for_due_time_and_backs_off() {
        assert_eq!(remaining(100, 0, 100), 604800);
        assert_eq!(remaining(100, 0, 604900), 0);
        assert_eq!(remaining(100, 700000, 604900), 95100);
        assert_eq!(remaining(100, 700000, 700001), 0);
    }
}
