//! Software Updates settings pages.
use super::*;

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

/// Responsive two-column status rows; wrap naturally on narrow Settings panels.
fn update_status_row(ui: &mut Ui, p: Palette, label: &str, value: &str, strong: bool) {
    let value = RichText::new(value).color(p.text);
    let value = if strong { value.strong() } else { value };
    if ui.available_width() < 300.0 {
        ui.label(RichText::new(label).color(p.muted));
        ui.label(value);
    } else {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(value);
            });
        });
    }
}

fn update_navigation_row(ui: &mut Ui, p: Palette, label: &str) -> bool {
    let width = ui.available_width().max(1.0);
    let galley = ui.painter().layout(
        label.to_owned(),
        FontId::proportional(14.5),
        p.text,
        (width - 34.0).max(1.0),
    );
    let height = (galley.size().y + 20.0).max(44.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, quick_hover(p));
    }
    ui.painter().galley(
        pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    let c = pos2(rect.right() - 12.0, rect.center().y);
    ui.painter().add(Shape::line(
        vec![
            c + vec2(-3.0, -5.0),
            c + vec2(2.0, 0.0),
            c + vec2(-3.0, 5.0),
        ],
        Stroke::new(1.5_f32, p.muted),
    ));
    if response.has_focus() {
        focus_ring(ui.painter(), rect, 6.0, p);
    }
    let clicked = settings_activated(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand);
    clicked
}

pub(super) fn update_status_ui(
    ui: &mut Ui,
    p: Palette,
    update: &UpdateStatus,
    last_checked: &str,
    beta: bool,
    out: &mut Vec<Command>,
) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        if !paint_themed_settings_icon(ui.painter(), rect, p, false) {
            glyph(ui.painter(), rect.center(), Icon::Refresh, p.text);
        }
        ui.label(RichText::new("DesktopUI").size(19.0).strong().color(p.text));
    });
    ui.add_space(4.0);
    ui.separator();
    update_status_row(
        ui,
        p,
        "Last Checked",
        if last_checked.is_empty() {
            "Not checked yet"
        } else {
            last_checked
        },
        false,
    );
    update_status_row(ui, p, "Installed Version", env!("CARGO_PKG_VERSION"), true);
    update_status_row(
        ui,
        p,
        "Release Channel",
        if beta { "Preview / beta" } else { "Stable" },
        false,
    );
    match update {
        UpdateStatus::Idle => msg(ui, p, "Check for the latest version of DesktopUI."),
        UpdateStatus::Unconfigured => {
            msg(
                ui,
                p,
                "Updates are not configured. Set the GitHub repository when building DesktopUI.",
            );
        }
        UpdateStatus::Checking => {
            ui.horizontal(|ui| {
                ui.add(Spinner::new().size(18.0).color(p.accent));
                ui.label("Looking for updates…");
            });
        }
        UpdateStatus::Current => {
            let green = if quick_light(p) {
                Color32::from_rgb(26, 125, 68)
            } else {
                Color32::from_rgb(91, 210, 143)
            };
            ui.label(RichText::new("You're up to date").strong().color(green));
        }
        UpdateStatus::Available(release) => {
            let rollback = semver::Version::parse(&release.version)
                .ok()
                .zip(semver::Version::parse(env!("CARGO_PKG_VERSION")).ok())
                .is_some_and(|(target, current)| target < current);
            ui.label(
                RichText::new(if rollback {
                    format!("Earlier version {} is available", release.version)
                } else {
                    format!("Version {} is available", release.version)
                })
                .strong()
                .color(p.text),
            );
            msg(
                ui,
                p,
                &format!("{:.1} MB · Windows installer", mb(release.setup_size)),
            );
            if ui
                .add_sized(
                    [ui.available_width().max(1.0), 42.0],
                    Button::new(
                        RichText::new(if rollback {
                            "Install earlier version…"
                        } else {
                            "Update Now…"
                        })
                        .strong()
                        .color(p.on_accent),
                    )
                    .fill(p.accent),
                )
                .clicked()
            {
                out.push(Command::InstallUpdate);
            }
            msg(
                ui,
                p,
                if rollback {
                    "Older releases may not understand newer settings. Backups are preserved."
                } else {
                    "Your settings and pinned apps are kept when setup finishes."
                },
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
            if ui
                .add_enabled(!REPO.is_empty(), Button::new("Retry"))
                .clicked()
            {
                out.push(Command::RetryUpdate);
            }
        }
    }
    ui.add_space(6.0);
    let can_check = !update.busy() && !REPO.is_empty();
    let label = if matches!(update, UpdateStatus::Checking) {
        "Checking…"
    } else {
        "Check for Updates"
    };
    let primary = !matches!(update, UpdateStatus::Available(_) | UpdateStatus::Failed(_));
    let button = if primary {
        Button::new(RichText::new(label).strong().color(p.on_accent)).fill(p.accent)
    } else {
        Button::new(label)
    };
    if ui
        .add_enabled_ui(can_check, |ui| {
            ui.add_sized([ui.available_width().max(1.0), 42.0], button)
        })
        .inner
        .clicked()
    {
        out.push(Command::CheckUpdates);
    }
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
        InfoPage::First => {
            settings_card(ui, p, "", |ui| {
                update_status_ui(
                    ui,
                    p,
                    update,
                    &settings.last_update_check,
                    settings.beta_updates,
                    out,
                );
            });
            settings_card(ui, p, "What's new", |ui| {
                ui.label(
                    RichText::new(format!("Discover DesktopUI {}", env!("CARGO_PKG_VERSION")))
                        .size(19.0)
                        .strong()
                        .color(p.text),
                );
                msg(
                    ui,
                    p,
                    "See the latest improvements and changes in your installed version.",
                );
                if update_navigation_row(ui, p, "What's new") {
                    out.push(Command::ShowWhatsNew);
                }
            });
            settings_card(ui, p, "Update preferences", |ui| {
                settings_switch(
                    ui,
                    p,
                    &mut settings.auto_check_updates,
                    "Automatically check for updates",
                );
                ui.separator();
                settings_switch(
                    ui,
                    p,
                    &mut settings.update_notifications,
                    "Notify when an update is available",
                );
                ui.separator();
                if update_navigation_row(ui, p, "Manage update preferences") {
                    open_settings_link(ui.ctx(), SettingsTab::Updates, InfoPage::Second);
                }
            });
        }
        InfoPage::Second => {
            settings_card(ui, p, "Automatic updates", |ui| {
                resettable_detail_switch(
                    ui,
                    p,
                    &mut settings.auto_check_updates,
                    factory_settings().auto_check_updates,
                    "Automatically check for updates",
                    "Let DesktopUI look for new releases in the background.",
                    Some(Icon::Refresh),
                );
                resettable_detail_switch(
                    ui,
                    p,
                    &mut settings.update_notifications,
                    factory_settings().update_notifications,
                    "Notify when an update is available",
                    "Show a dock alert when an update is ready.",
                    Some(Icon::Refresh),
                );
                msg(
                    ui,
                    p,
                    &format!(
                        "Other notification settings are in {}.",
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
            settings_card(ui, p, "", |ui| {
                ui.label(
                    RichText::new(format!(
                        "What's new in DesktopUI {}",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(20.0)
                    .strong()
                    .color(p.text),
                );
                changelog_ui::installed_highlights(ui, p);
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_summary_page_does_not_start_updates() {
        for light in [true, false] {
            let ctx = Context::default();
            let mut settings = Settings::default();
            let mut out = Vec::new();
            ctx.data_mut(|d| d.insert_temp(Id::new(SettingsTab::Updates.id()), InfoPage::Fourth));
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 560.0))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ScrollArea::vertical().show(ui, |ui| {
                            updates_ui(
                                ui,
                                Palette::new(light),
                                &mut settings,
                                &UpdateStatus::Current,
                                &mut out,
                            );
                        });
                    });
                },
            );
            assert!(out.is_empty());
        }
    }
}
