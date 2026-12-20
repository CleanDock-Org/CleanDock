//! Software Updates settings pages.
use super::*;

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

pub(super) fn update_status_ui(
    ui: &mut Ui,
    p: Palette,
    update: &UpdateStatus,
    out: &mut Vec<Command>,
) {
    ui.label(
        RichText::new(format!("Installed version {}", env!("CARGO_PKG_VERSION")))
            .size(14.0)
            .color(p.muted),
    );
    Frame::none()
        .fill(p.tile)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(10.0_f32)
        .inner_margin(15.0_f32)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            match update {
                UpdateStatus::Idle => {
                    ui.label(
                        RichText::new("Ready to check for updates")
                            .size(20.0)
                            .strong()
                            .color(p.text),
                    );
                    msg(ui, p, "Check for the latest stable version of CleanDock.");
                }
                UpdateStatus::Unconfigured => {
                    ui.label(
                        RichText::new("Updates not configured")
                            .size(20.0)
                            .strong()
                            .color(p.text),
                    );
                    msg(ui, p, "Set the GitHub repository when building CleanDock.");
                }
                UpdateStatus::Checking => {
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new().size(26.0).color(p.accent));
                        ui.label(
                            RichText::new("Checking for updates…")
                                .size(20.0)
                                .strong()
                                .color(p.text),
                        );
                    });
                    msg(ui, p, "Looking for a newer stable release.");
                }
                UpdateStatus::Current => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                        let green = if quick_light(p) {
                            Color32::from_rgb(26, 125, 68)
                        } else {
                            Color32::from_rgb(91, 210, 143)
                        };
                        ui.painter()
                            .circle_stroke(r.center(), 11.0, Stroke::new(1.8_f32, green));
                        ui.painter().add(Shape::line(
                            vec![
                                r.center() + vec2(-5., 0.),
                                r.center() + vec2(-1., 4.),
                                r.center() + vec2(6., -4.),
                            ],
                            Stroke::new(2.0_f32, green),
                        ));
                        ui.label(
                            RichText::new("You're up to date")
                                .size(21.0)
                                .strong()
                                .color(p.text),
                        );
                    });
                    msg(ui, p, "You have the latest stable release.");
                }
                UpdateStatus::Available(release) => {
                    ui.label(
                        RichText::new(format!("Version {} is available", release.version))
                            .size(20.0)
                            .strong()
                            .color(p.accent),
                    );
                    msg(
                        ui,
                        p,
                        &format!("{:.1} MB · Windows installer", mb(release.setup_size)),
                    );
                    if ui
                        .add(
                            Button::new(RichText::new("Update Now…").strong().color(p.on_accent))
                                .fill(p.accent),
                        )
                        .clicked()
                    {
                        out.push(Command::InstallUpdate);
                    }
                    msg(
                        ui,
                        p,
                        "Your settings and pinned apps are kept when setup finishes.",
                    );
                }
                UpdateStatus::Downloading {
                    release,
                    received,
                    total,
                } => {
                    ui.label(
                        RichText::new(format!("Downloading version {}", release.version))
                            .strong()
                            .color(p.text),
                    );
                    ui.add(ProgressBar::new(update.progress().unwrap_or(0.0)).show_percentage());
                    msg(
                        ui,
                        p,
                        &format!("{:.1} / {:.1} MB", mb(*received), mb(*total)),
                    );
                    if ui.button("Cancel download").clicked() {
                        out.push(Command::CancelUpdate);
                    }
                }
                UpdateStatus::Cancelling => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Cancelling download…");
                    });
                }
                UpdateStatus::InstallerOpen => {
                    ui.label("Installer open. Follow the setup instructions to finish.");
                }
                UpdateStatus::Finished(message) => {
                    ui.label(message);
                }
                UpdateStatus::Failed(message) => {
                    ui.label(
                        RichText::new("Couldn't check or install updates")
                            .strong()
                            .color(p.danger),
                    );
                    ui.label(message);
                    show_error_suggestion(ui, p, message);
                }
            }
        });
    ui.add_space(6.0);
    let can_check = !update.busy() && !REPO.is_empty();
    ui.horizontal_wrapped(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        if !paint_themed_settings_icon(ui.painter(), icon_rect, p, false) {
            glyph(ui.painter(), icon_rect.center(), Icon::Refresh, p.text);
        }
        if ui
            .add_enabled(
                can_check,
                Button::new(
                    RichText::new(catalog::label(catalog::UPDATES, InfoPage::First))
                        .color(p.on_accent),
                )
                .fill(p.accent),
            )
            .clicked()
        {
            out.push(Command::CheckUpdates);
        }
    });
    ui.label(
        RichText::new("Downloads are checked against the release SHA-256 before setup opens.")
            .small()
            .color(p.muted),
    );
}

pub(super) fn updates_ui(
    ui: &mut Ui,
    p: Palette,
    settings: &mut Settings,
    update: &UpdateStatus,
    out: &mut Vec<Command>,
) {
    let page = section_navigation(
        ui,
        p,
        SettingsTab::Updates,
        catalog::UPDATES,
        settings_motion_enabled(settings),
    );
    match page {
        InfoPage::First => update_status_ui(ui, p, update, out),
        InfoPage::Second => {
            settings_card(ui, p, "Automatic updates", |ui| {
                resettable_detail_switch(
                    ui,
                    p,
                    &mut settings.auto_check_updates,
                    factory_settings().auto_check_updates,
                    "Automatically check for updates",
                    "Let CleanDock look for new releases in the background.",
                    Some(Icon::Refresh),
                );
                msg(
                    ui,
                    p,
                    &format!(
                        "Dock update alerts are managed in {}.",
                        catalog::location(
                            SettingsTab::System,
                            catalog::GENERAL,
                            GeneralPage::Notifications
                        )
                    ),
                );
            });
            settings_card(ui, p, "Update channel", |ui| {
                ui.add_enabled_ui(!update.busy(), |ui| {
            setting_heading(ui, p, &mut settings.beta_updates, factory_settings().beta_updates, "Release channel");
            settings_choice(ui, p, &mut settings.beta_updates, false, "Stable (recommended)", "Receive regular public releases.");
            settings_choice(ui, p, &mut settings.beta_updates, true, "Preview / beta", "Try newer prerelease builds; these may contain bugs.");
            if settings.beta_updates {
                msg(ui, p, "Preview releases may contain bugs. Downloads still require verified installers and checksums.");
            }
            if ui.button(format!("Reset {}", catalog::label(catalog::UPDATES, InfoPage::Second))).clicked() {
                settings.beta_updates = false;
                settings.auto_check_updates = Settings::default().auto_check_updates;
                settings.update_notifications = Settings::default().update_notifications;
            }
        });
                msg(ui, p, "A local preferences backup is created before installation. Changing channels requires a new update check.");
            });
            if ui.button("Manage installed apps").clicked() {
                out.push(Command::Uri(uri::APPS));
            }
            ui.label(
                RichText::new(
                    "Downloads are checked against the release SHA-256 before setup opens.",
                )
                .small()
                .color(p.muted),
            );
        }
        InfoPage::Fourth => {
            changelog_ui::show(ui, p, update);
            ui.separator();
            if !REPO.is_empty() {
                ui.hyperlink_to(
                    "View GitHub releases",
                    format!("https://github.com/{REPO}/releases"),
                );
            }
        }
        _ => {}
    }
}
