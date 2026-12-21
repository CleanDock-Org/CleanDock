//! General settings, taskbar integration, notifications and startup.
use super::*;

pub(super) fn system_tab(
    ui: &mut Ui,
    p: Palette,
    next: &mut Settings,
    startup: bool,
    out: &mut Vec<Command>,
) {
    let page = section_navigation(
        ui,
        p,
        SettingsTab::System,
        catalog::GENERAL,
        settings_motion_enabled(next),
    );
    match page {
        GeneralPage::Home => {}
        GeneralPage::Taskbar => {
            settings_card(ui, p, "", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.mode,
                    factory_settings().mode,
                    "Taskbar mode",
                );
                let mut choice = next.mode;
                if ui.available_width() >= 460.0 {
                    ui.columns(2, |columns| {
                        if taskbar_choice(&mut columns[0], p, choice, Mode::Floating) {
                            choice = Mode::Floating;
                        }
                        if taskbar_choice(&mut columns[1], p, choice, Mode::Replacement) {
                            choice = Mode::Replacement;
                        }
                    });
                } else {
                    for mode in [Mode::Floating, Mode::Replacement] {
                        if taskbar_choice(ui, p, choice, mode) {
                            choice = mode;
                        }
                    }
                }
                next.mode = choice;
            });
            settings_card(ui, p, "", |ui| {
                ui.label(
                    RichText::new("Taskbar behavior")
                        .size(18.0)
                        .strong()
                        .color(p.text),
                );
                ui.separator();
                ui.add_enabled_ui(next.mode == Mode::Replacement, |ui| {
                    resettable_detail_switch(
                        ui, p, &mut next.hide_native_taskbar,
                        factory_settings().hide_native_taskbar,
                        "Prevent native taskbar edge reveal",
                        "Available in Replacement mode.",
                        None,
                    );
                    if next.mode == Mode::Replacement {
                        msg(ui, p, &format!("The Windows key alone is suppressed in Replacement mode. Change the launcher shortcut in {}.",
                            catalog::location(SettingsTab::System, catalog::GENERAL, GeneralPage::Shortcuts)));
                    }
                });
            });
            if let Some(warning) = conflict_warning() {
                ui.label(RichText::new(warning).color(p.danger));
            }
            msg(ui, p, compatibility_scan_status());
            msg(ui, p, "Detection is advisory. If taskbar behavior is unexpected, use Floating mode or Restore taskbar.");
            if settings_nav_detail_row(
                ui,
                p,
                "Dock visibility and screen space",
                &catalog::location(
                    SettingsTab::Appearance,
                    catalog::DESKTOP,
                    DesktopPage::Display,
                ),
                Icon::Sliders,
                false,
            ) {
                open_settings_link(ui.ctx(), SettingsTab::Appearance, DesktopPage::Display);
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Windows taskbar settings").clicked() {
                    out.push(Command::Uri(uri::TASKBAR));
                }
                if ui.button("Restore taskbar").clicked() {
                    out.push(Command::Restore);
                }
            });
        }
        GeneralPage::Notifications => {
            settings_card(ui, p, "App notifications", |ui| {
                resettable_detail_switch(
                    ui, p, &mut next.show_notification_badges,
                    factory_settings().show_notification_badges,
                    "App notification badges",
                    "Attention indicators clear when the app is opened. Exact counts require Windows notification access.",
                    Some(Icon::Gear),
                );
                if ui
                    .add_enabled(
                        next.show_notification_badges,
                        Button::new("Allow Windows notification counts"),
                    )
                    .clicked()
                {
                    out.push(Command::NotificationAccess);
                }
                ui.separator();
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
            });
            settings_card(ui, p, "Activity and attention", |ui| {
                CollapsingHeader::new("History and attention effects").show(ui, |ui| {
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
                if settings_detail_switch(ui, p, &mut startup, "Launch when I sign in",
                    "Start CleanDock when Windows creates your desktop, and restart it on unlock if needed.",
                    Some(Icon::Power)).changed() {
                    out.push(Command::Startup(startup));
                }
                ui.separator();
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.show_welcome,
                    factory_settings().show_welcome,
                    "Show welcome screen on manual launch",
                    "The welcome screen never delays automatic sign-in startup.",
                    Some(Icon::Window),
                );
                if ui.button("Show welcome screen  ›").clicked() {
                    out.push(Command::ShowWelcome);
                }
            });
            settings_card(ui, p, "Protection & recovery", |ui| {
                resettable_detail_switch(ui,p,&mut next.lock_dock_layout,false,
                    "Lock dock arrangement",
                    "Prevent accidental drag, resize, pin, unpin and context-menu layout changes. You can still edit settings deliberately.",None);
                ui.separator();
                ui.label(RichText::new("Always-on file protection").strong());
                msg(ui,p,"Guarded file writes, size limits, external-edit detection and two integrity-checked recovery generations are built in. Recycle Bin deletion is handled only by Windows Explorer.");
                if ui.button("Restore last healthy layout…").clicked() {
                    out.push(Command::RestoreRecoverySnapshot);
                }
                msg(ui,p,"Recovery changes preferences only. Protected Windows actions must be enabled again individually.");
            });
            settings_card(ui, p, "Maintenance", |ui| {
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.emergency_restore,
                    factory_settings().emergency_restore,
                    "Emergency restore shortcut",
                    "Quickly restore the Windows taskbar if you need to recover it.",
                    Some(Icon::Refresh),
                );
                shortcut_keycaps(ui, p, &["Ctrl", "Alt", "Shift", "D"]);
                ui.separator();
                let diagnostics_id = ui.id().with("diagnostics-and-backups");
                let mut expanded = ui
                    .ctx()
                    .data_mut(|d| d.get_temp::<bool>(diagnostics_id).unwrap_or(false));
                if settings_nav_detail_row(
                    ui,
                    p,
                    "Diagnostics and backups",
                    "Manage local backups and troubleshoot issues.",
                    Icon::Clipboard,
                    expanded,
                ) {
                    expanded = !expanded;
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(diagnostics_id, expanded));
                }
                if expanded {
                    resettable_detail_switch(
                        ui,
                        p,
                        &mut next.diagnostic_logging,
                        factory_settings().diagnostic_logging,
                        "Keep session diagnostic log",
                        "Recent errors and recovery events stay in memory; nothing is uploaded.",
                        None,
                    );
                    ui.label(startup_summary());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Export preferences").clicked() {
                            out.push(Command::ExportProfile);
                        }
                        if ui.button("Import preferences").clicked() {
                            out.push(Command::ImportProfile);
                        }
                        if ui.button("Create backup").clicked() {
                            out.push(Command::BackupPreferences);
                        }
                        if ui.button("Restore update backup").clicked() {
                            out.push(Command::RestoreBackup);
                        }
                        if !REPO.is_empty() {
                            ui.hyperlink_to(
                                "Previous releases",
                                format!("https://github.com/{REPO}/releases"),
                            );
                        }
                    });
                    if ui
                        .button(format!("Reset {} preferences", SettingsTab::System.label()))
                        .clicked()
                    {
                        reset_general(next);
                    }
                    msg(ui, p, "Reset preserves taskbar mode, startup registration, pins and update channel.");
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Refresh system status").clicked() {
                    out.push(Command::Refresh);
                }
                if ui
                    .add(
                        Button::new(RichText::new("Quit CleanDock").color(p.danger))
                            .fill(p.panel)
                            .stroke(Stroke::new(1.0_f32, p.danger)),
                    )
                    .clicked()
                {
                    out.push(Command::Quit);
                }
            });
        }
    }
}

/// Self-contained vector preview: no screenshots, external files or live windows.
fn taskbar_preview(painter: &Painter, rect: Rect, mode: Mode, light: bool) {
    let painter = painter.with_clip_rect(rect);
    let base = if light {
        Color32::from_rgb(220, 225, 233)
    } else {
        Color32::from_rgb(43, 48, 58)
    };
    let ridge = if light {
        Color32::from_rgb(180, 190, 206)
    } else {
        Color32::from_rgb(64, 72, 87)
    };
    let foreground = if light {
        Color32::from_rgb(143, 157, 180)
    } else {
        Color32::from_rgb(35, 40, 50)
    };
    painter.rect_filled(rect, 8.0, base);
    let at = |x: f32, y: f32| {
        pos2(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    painter.add(Shape::convex_polygon(
        vec![
            at(0.0, 0.68),
            at(0.44, 0.04),
            at(1.0, 0.63),
            at(1.0, 1.0),
            at(0.0, 1.0),
        ],
        ridge,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![at(0.0, 0.8), at(0.36, 0.4), at(0.84, 1.0), at(0.0, 1.0)],
        foreground,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![at(0.50, 1.0), at(1.0, 0.47), at(1.0, 1.0)],
        foreground,
        Stroke::NONE,
    ));
    let screen_y = if mode == Mode::Floating { 0.72 } else { 0.86 };
    let window = Rect::from_min_max(at(0.22, 0.13), at(0.78, 0.59));
    let glass = if light {
        Color32::from_rgb(248, 249, 251)
    } else {
        Color32::from_rgb(28, 32, 40)
    };
    painter.rect_filled(window, 5.0, glass);
    painter.rect_stroke(
        window,
        5.0,
        Stroke::new(0.8_f32, Color32::from_white_alpha(90)),
    );
    for i in 0..3 {
        painter.circle_filled(
            pos2(window.left() + 7.0 + i as f32 * 5.0, window.top() + 6.0),
            1.5,
            [
                Color32::from_rgb(242, 122, 126),
                Color32::from_rgb(242, 196, 109),
                Color32::from_rgb(107, 206, 170),
            ][i],
        );
    }
    for i in 0..3 {
        let y = window.top() + window.height() * (0.38 + i as f32 * 0.16);
        painter.line_segment(
            [
                pos2(window.left() + window.width() * 0.10, y),
                pos2(window.left() + window.width() * (0.62 - i as f32 * 0.1), y),
            ],
            Stroke::new(2.0_f32, ridge),
        );
    }
    let dock = Rect::from_center_size(
        at(0.50, screen_y),
        vec2(rect.width() * 0.64, (rect.height() * 0.22).min(24.0)),
    );
    painter.rect_filled(dock, 7.0, Color32::from_rgba_unmultiplied(16, 25, 42, 225));
    painter.rect_stroke(
        dock,
        7.0,
        Stroke::new(0.7_f32, Color32::from_white_alpha(95)),
    );
    let colors = [
        Color32::from_rgb(111, 162, 246),
        Color32::from_rgb(126, 205, 221),
        Color32::from_rgb(129, 205, 174),
        Color32::from_rgb(230, 153, 192),
        Color32::from_rgb(241, 193, 117),
        Color32::from_rgb(178, 163, 237),
    ];
    let size = (dock.width() / 10.0).min(dock.height() - 6.0).max(1.0);
    let step = dock.width() / 7.0;
    for (i, color) in colors.into_iter().enumerate() {
        let app = Rect::from_center_size(
            pos2(dock.left() + step * (i as f32 + 1.0), dock.center().y),
            vec2(size, size),
        );
        painter.rect_filled(app, 3.0, color);
        painter.circle_filled(app.center(), size * 0.22, Color32::from_white_alpha(150));
    }
    if mode == Mode::Floating {
        let bar = Rect::from_min_max(at(0.0, 0.89), at(1.0, 1.0));
        painter.rect_filled(bar, 0.0, Color32::from_rgb(22, 29, 44));
        for i in 0..5 {
            let tile = Rect::from_center_size(at(0.40 + i as f32 * 0.05, 0.945), vec2(5.0, 5.0));
            painter.rect_filled(tile, 1.0, colors[i]);
        }
        painter.line_segment(
            [at(0.90, 0.945), at(0.97, 0.945)],
            Stroke::new(1.5_f32, Color32::LIGHT_GRAY),
        );
    }
}

/// Whole card is accessible by keyboard and clicking; selection does not perform
/// shell operations directly. It follows the existing validated Apply command.
fn taskbar_choice(ui: &mut Ui, p: Palette, current: Mode, mode: Mode) -> bool {
    let (title, detail) = match mode {
        Mode::Floating => ("Floating", "Keep the Windows taskbar alongside CleanDock."),
        Mode::Replacement => (
            "Replacement",
            "Use CleanDock instead of the Windows taskbar.",
        ),
    };
    let width = ui.available_width().max(1.0);
    let art_height = (width * 0.44).clamp(78.0, 132.0);
    let copy = ui.painter().layout(
        detail.to_owned(),
        FontId::proportional(12.5),
        p.muted,
        (width - 52.0).max(1.0),
    );
    let height = 14.0 + 22.0 + copy.size().y + 13.0 + art_height + 14.0;
    let selected = current == mode;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, title)
    });
    let border = if selected || response.hovered() {
        p.accent
    } else {
        p.border
    };
    ui.painter().rect_filled(rect, 9.0, p.panel);
    ui.painter().rect_stroke(
        rect,
        9.0,
        Stroke::new(if selected { 1.4_f32 } else { 1.0_f32 }, border),
    );
    let row_y = rect.top() + 24.0;
    fitted(
        ui.painter(),
        Rect::from_min_max(
            pos2(rect.left() + 40.0, row_y - 10.0),
            pos2(rect.right() - 12.0, row_y + 10.0),
        ),
        title,
        16.0,
        p.text,
    );
    let center = pos2(rect.left() + 23.0, row_y);
    if selected {
        ui.painter().circle_filled(center, 9.5, p.accent);
        ui.painter().add(Shape::line(
            vec![
                center + vec2(-4.0, 0.0),
                center + vec2(-1.0, 3.0),
                center + vec2(5.0, -4.0),
            ],
            Stroke::new(1.7_f32, p.on_accent),
        ));
    } else {
        ui.painter()
            .circle_stroke(center, 9.0, Stroke::new(1.2_f32, p.muted));
    }
    let art = Rect::from_min_size(
        pos2(rect.left() + 14.0, rect.bottom() - 14.0 - art_height),
        vec2((rect.width() - 28.0).max(1.0), art_height),
    );
    ui.painter()
        .galley(pos2(rect.left() + 40.0, row_y + 12.0), copy, p.muted);
    taskbar_preview(ui.painter(), art, mode, quick_light(p));
    ui.painter()
        .rect_stroke(art, 8.0, Stroke::new(0.8_f32, p.border));
    if response.has_focus() {
        focus_ring(ui.painter(), rect, 9.0, p);
    }
    let clicked = settings_activated(ui, &response);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(detail);
    clicked
}

fn shortcut_keycaps(ui: &mut Ui, p: Palette, keys: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("+").color(p.muted));
            }
            Frame::none()
                .fill(p.panel)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(6.0_f32)
                .inner_margin(6.0_f32)
                .show(ui, |ui| {
                    ui.label(RichText::new(*key).monospace().color(p.text));
                });
        }
    });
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
    next.lock_dock_layout = d.lock_dock_layout;
    next.shortcuts = d.shortcuts;
    next.show_welcome = d.show_welcome;
}
