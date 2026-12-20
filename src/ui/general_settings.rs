//! General settings, taskbar integration, notifications and startup.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum GeneralPage {
    #[default]
    Home,
    Taskbar,
    Notifications,
    Startup,
    Shortcuts,
}

pub(super) fn system_tab(
    ui: &mut Ui,
    p: Palette,
    next: &mut Settings,
    startup: bool,
    out: &mut Vec<Command>,
) {
    let id = Id::new("general-subpage");
    let mut page = ui
        .ctx()
        .data_mut(|d| d.get_temp::<GeneralPage>(id).unwrap_or_default());
    if page != GeneralPage::Home && ui.button("‹ General").clicked() {
        page = GeneralPage::Home;
    }
    let previous = ui
        .ctx()
        .data_mut(|d| d.get_temp::<GeneralPage>(id).unwrap_or_default());
    let now = ui.ctx().input(|i| i.time);
    let transition = id.with("transition");
    let started = ui.ctx().data_mut(|d| {
        let started = if previous != page {
            now
        } else {
            d.get_temp::<f64>(transition).unwrap_or(now)
        };
        d.insert_temp(transition, started);
        started
    });
    if next.animations && !next.reduced_motion && !next.low_resource_mode {
        let progress = ((now - started) / 0.16).clamp(0.0, 1.0) as f32;
        ui.set_opacity(0.75 + 0.25 * progress);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    match page {
        GeneralPage::Home => {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(vec2(82.0, 82.0), Sense::hover());
                if !paint_embedded_icon(
                    ui.painter(),
                    rect,
                    "General",
                    include_bytes!(concat!(env!("OUT_DIR"), "/SettingsGeneral-Icon.ico")),
                ) {
                    ui.painter().rect_filled(rect, 18.0, p.tile);
                    glyph(ui.painter(), rect.center(), Icon::Gear, p.text);
                }
                ui.label(RichText::new("General").size(28.0).strong().color(p.text));
                ui.label(
                    RichText::new("Broad system-wide preferences")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(12.0);
            });
            for (target, label, icon) in [
                (GeneralPage::Startup, "Startup & Maintenance", Icon::Refresh),
                (GeneralPage::Taskbar, "Taskbar Integration", Icon::Sliders),
                (GeneralPage::Shortcuts, "Keyboard Shortcuts", Icon::Sliders),
                (GeneralPage::Notifications, "Notifications", Icon::Gear),
            ] {
                if settings_nav_row(ui, p, label, icon) {
                    page = target;
                    ui.ctx().request_repaint();
                }
            }
        }
        GeneralPage::Taskbar => {
            settings_card(ui, p, "Taskbar integration", |ui| {
                if let Some(warning) = conflict_warning() {
                    ui.label(RichText::new(warning).color(p.danger));
                }
                msg(ui, p, "Compatibility checks known apps and Explorer modules. Unknown or inaccessible customizations may still be missed.");
                setting_heading(
                    ui,
                    p,
                    &mut next.mode,
                    factory_settings().mode,
                    "Taskbar mode",
                );
                ui.radio_value(&mut next.mode, Mode::Floating, "Floating");
                msg(ui, p, "Keep the Windows taskbar alongside CleanDock.");
                ui.radio_value(&mut next.mode, Mode::Replacement, "Replacement");
                msg(ui, p, "Use CleanDock instead of the Windows taskbar.");
                ui.separator();
                ui.add_enabled_ui(next.mode == Mode::Replacement, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.hide_native_taskbar,
                        factory_settings().hide_native_taskbar,
                        "Prevent native taskbar edge reveal",
                    );
                    msg(
                        ui,
                        p,
                        "The Windows key alone is suppressed in Replacement mode. Change the launcher shortcut in General → Keyboard Shortcuts.",
                    );
                });
                msg(ui, p, "Dock visibility and screen space are under Desktop & Dock → Display & Position.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Windows taskbar settings").clicked() {
                        out.push(Command::Uri(uri::TASKBAR));
                    }
                    if ui.button("Restore taskbar").clicked() {
                        out.push(Command::Restore);
                    }
                });
            });
        }
        GeneralPage::Notifications => {
            settings_card(ui, p, "Notifications", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_notification_badges,
                    factory_settings().show_notification_badges,
                    "App notification badges",
                );
                msg(ui, p, "Red attention indicators clear when you open the app. Exact counts require Windows notification access.");
                if ui
                    .add_enabled(
                        next.show_notification_badges,
                        Button::new("Allow Windows notification counts"),
                    )
                    .clicked()
                {
                    out.push(Command::NotificationAccess);
                }
                resettable_switch(
                    ui,
                    p,
                    &mut next.do_not_disturb,
                    factory_settings().do_not_disturb,
                    "Quiet dock notifications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.update_notifications,
                    factory_settings().update_notifications,
                    "Show CleanDock update notifications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.custom_notification_center,
                    factory_settings().custom_notification_center,
                    "CleanDock notification center",
                );
                CollapsingHeader::new("Activity and attention effects").show(ui, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.notification_history,
                        factory_settings().notification_history,
                        "Keep session activity",
                    );
                    ui.add_enabled_ui(next.show_notification_badges, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.notification_bounce,
                            factory_settings().notification_bounce,
                            "Flash attention badges",
                        );
                        resettable_switch(
                            ui,
                            p,
                            &mut next.notification_wiggle,
                            factory_settings().notification_wiggle,
                            "Wiggle icons requesting attention",
                        );
                        setting_heading(
                            ui,
                            p,
                            &mut next.notification_bounce_secs,
                            factory_settings().notification_bounce_secs,
                            "Flash duration",
                        );
                        ui.add_enabled(
                            next.notification_bounce,
                            Slider::new(&mut next.notification_bounce_secs, 1..=15).suffix(" s"),
                        );
                    });
                });
                if !next.muted_apps.is_empty() && ui.button("Unmute all apps").clicked() {
                    next.muted_apps.clear();
                }
                msg(ui, p, "Only app names and notification IDs are read; notification messages are not collected.");
            });
        }
        GeneralPage::Shortcuts => shortcut_settings::show(ui, p, &mut next.shortcuts),
        GeneralPage::Startup => {
            settings_card(ui, p, "Startup", |ui| {
                let mut startup = startup;
                if settings_switch(ui, p, &mut startup, "Launch when I sign in").changed() {
                    out.push(Command::Startup(startup));
                }
                msg(
                    ui,
                    p,
                    "Start CleanDock when Windows creates your interactive desktop, and restart it on unlock if it is not already running.",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_welcome,
                    factory_settings().show_welcome,
                    "Show welcome screen on manual launch",
                );
                if ui.button("Show welcome screen").clicked() {
                    out.push(Command::ShowWelcome);
                }
                msg(
                    ui,
                    p,
                    "The welcome screen never delays automatic sign-in startup.",
                );
            });
            settings_card(ui, p, "Maintenance", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.emergency_restore,
                    factory_settings().emergency_restore,
                    "Emergency restore shortcut",
                );
                msg(
                    ui,
                    p,
                    "Ctrl + Alt + Shift + D restores the Windows taskbar.",
                );
                CollapsingHeader::new("Diagnostics and backups").show(ui, |ui| {
                    resettable_switch(ui, p, &mut next.diagnostic_logging, factory_settings().diagnostic_logging, "Keep session diagnostic log");
                    msg(ui, p, "Recent errors and recovery events stay in memory; nothing is uploaded.");
                    ui.label(startup_summary());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Export preferences").clicked() { out.push(Command::ExportProfile); }
                        if ui.button("Import preferences").clicked() { out.push(Command::ImportProfile); }
                        if ui.button("Create backup").clicked() { out.push(Command::BackupPreferences); }
                        if ui.button("Restore update backup").clicked() { out.push(Command::RestoreBackup); }
                        if ui.button("Previous releases").clicked() { out.push(Command::Uri("https://github.com/CleanDock-Org/CleanDock/releases")); }
                    });
                    if ui.button("Reset General preferences").clicked() { reset_general(next); }
                    msg(ui, p, "Reset preserves taskbar mode, startup registration, pins and update channel.");
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Refresh system status").clicked() {
                        out.push(Command::Refresh);
                    }
                    if ui
                        .button(RichText::new("Quit CleanDock").color(p.danger))
                        .clicked()
                    {
                        out.push(Command::Quit);
                    }
                });
            });
        }
    }
    if page != previous {
        ui.ctx().data_mut(|d| d.insert_temp(transition, now));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, page));
}

pub(super) fn reset_general(next: &mut Settings) {
    let d = Settings::default();
    next.intelligent_hide = d.intelligent_hide;
    next.avoid_window_overlap = d.avoid_window_overlap;
    next.fullscreen_hide = d.fullscreen_hide;
    next.hide_delay_ms = d.hide_delay_ms;
    next.reveal_delay_ms = d.reveal_delay_ms;
    next.notification_bounce = d.notification_bounce;
    next.notification_wiggle = d.notification_wiggle;
    next.notification_history = d.notification_history;
    next.diagnostic_logging = d.diagnostic_logging;
    next.update_notifications = d.update_notifications;
    next.custom_notification_center = d.custom_notification_center;
    next.notification_bounce_secs = d.notification_bounce_secs;
    next.do_not_disturb = d.do_not_disturb;
    // Preserve explicit per-app mutes and notification access choice.
    next.emergency_restore = d.emergency_restore;
    next.shortcuts = d.shortcuts;
    next.show_welcome = d.show_welcome;
}
