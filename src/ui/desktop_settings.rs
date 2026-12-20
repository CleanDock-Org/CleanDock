//! Desktop & Dock settings and live appearance preview.
use super::*;

/// Reset only the appearance-related fields, leaving everything else intact.
pub(super) fn reset_appearance(next: &mut Settings) {
    let d = Settings::default();
    next.theme = d.theme;
    next.icon_size = d.icon_size;
    next.icon_shape = d.icon_shape;
    next.dock_size = d.dock_size;
    next.dock_roundness = d.dock_roundness;
    next.icon_spacing = d.icon_spacing;
    next.magnification = d.magnification;
    next.opacity = d.opacity;
    next.liquid_glass = d.liquid_glass;
    next.control_center_blur = d.control_center_blur;
    next.dock_style = d.dock_style;
    next.classic_reflections = d.classic_reflections;
    next.launch_bounce = d.launch_bounce;
    next.live_previews = d.live_previews;
    next.animations = d.animations;
    next.low_resource_mode = d.low_resource_mode;
    next.compact_rendering = d.compact_rendering;
    next.show_running = d.show_running;
    next.show_tooltips = d.show_tooltips;
    next.show_clock = d.show_clock;
    next.clock_24h = d.clock_24h;
    next.show_widgets = d.show_widgets;
    next.show_media = d.show_media;
    next.adaptive_glass = d.adaptive_glass;
    next.custom_tint = d.custom_tint;
    next.tint = d.tint;
    next.indicator_style = d.indicator_style;
    next.animation_speed = d.animation_speed;
    next.animation_profile = d.animation_profile;
    next.classic_settings_ui = d.classic_settings_ui;
    next.reduced_motion = d.reduced_motion;
    next.battery_saver_mode = d.battery_saver_mode;
    next.show_recent_apps = d.show_recent_apps;
    next.folder_stacks = d.folder_stacks;
    next.folder_stack_list = d.folder_stack_list;
    next.spring_loaded_folders = d.spring_loaded_folders;
    next.show_recycle_bin = d.show_recycle_bin;
    next.show_minimized_windows = d.show_minimized_windows;
    next.show_separators = d.show_separators;
    next.task_view_button = d.task_view_button;
    next.application_overview = d.application_overview;
    next.double_click_minimize = d.double_click_minimize;
    next.minimize_feedback = d.minimize_feedback;
    next.quick_calculator = d.quick_calculator;
    next.quick_commands = d.quick_commands;
    next.recent_documents = d.recent_documents;
    next.ensure_dock_fit();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum DesktopPage {
    #[default]
    Home,
    Personalization,
    DockIcons,
    Motion,
    Contents,
    Launcher,
    Display,
}

/// A lightweight, local illustration rather than a desktop capture. Use the
/// draft values so it updates during slider drags, without creating windows.
pub(super) fn dock_appearance_preview(ui: &mut Ui, p: Palette, settings: &Settings) {
    ui.label(RichText::new("Live dock preview").strong().color(p.text));
    let light = match settings.theme {
        Theme::Light => true,
        Theme::Dark => false,
        Theme::System => quick_light(p),
    };
    let palette = Palette::new(light);
    let vertical = settings.dock_edge.vertical();
    let (scene, _) = ui.allocate_exact_size(
        vec2(
            ui.available_width().max(1.0),
            if vertical { 220.0 } else { 138.0 },
        ),
        Sense::hover(),
    );
    let painter = ui.painter().with_clip_rect(scene);
    let backdrop = if light {
        Color32::from_rgb(211, 226, 244)
    } else {
        Color32::from_rgb(30, 49, 73)
    };
    painter.rect_filled(scene, 12.0, backdrop);
    // Abstract desktop colors behind the translucent dock, not captured wallpaper.
    painter.circle_filled(
        scene.left_top() + vec2(scene.width() * 0.23, 18.0),
        70.0,
        if light {
            Color32::from_rgb(182, 208, 238)
        } else {
            Color32::from_rgb(47, 77, 109)
        },
    );
    let along = if vertical {
        scene.height()
    } else {
        scene.width()
    };
    let across = if vertical {
        scene.width()
    } else {
        scene.height()
    };
    let size = settings.icon_size.max(1.0);
    let magnified = size * settings.magnification;
    let length = size * 2.0 + magnified + settings.icon_spacing * 2.0 + 18.0;
    let thickness = settings.dock_size.max(size + 12.0);
    let envelope = thickness + (magnified - size).max(0.0);
    let scale = ((along - 16.0) / length)
        .min((across - 16.0) / envelope)
        .min(1.0)
        .max(0.01);
    let (length, thickness) = (length * scale, thickness * scale);
    let dock_size = if vertical {
        vec2(thickness, length)
    } else {
        vec2(length, thickness)
    };
    let center = match settings.dock_edge {
        DockEdge::Top => pos2(scene.center().x, scene.top() + thickness / 2.0 + 8.0),
        DockEdge::Bottom => pos2(scene.center().x, scene.bottom() - thickness / 2.0 - 8.0),
        DockEdge::Left => pos2(scene.left() + thickness / 2.0 + 8.0, scene.center().y),
        DockEdge::Right => pos2(scene.right() - thickness / 2.0 - 8.0, scene.center().y),
    };
    let dock = Rect::from_center_size(center, dock_size);
    let radius = crate::geometry::dock_corner_radius(dock, settings.effective_roundness());
    let base = if settings.custom_tint {
        Color32::from_rgb(settings.tint[0], settings.tint[1], settings.tint[2])
    } else if settings.dock_style == DockStyle::Retro {
        if light {
            Color32::from_rgb(210, 214, 220)
        } else {
            Color32::from_rgb(53, 58, 65)
        }
    } else {
        palette.panel
    };
    let alpha = (settings.opacity as f32 * 2.55).round() as u8;
    painter.rect_filled(
        dock,
        radius,
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha),
    );
    painter.rect_stroke(
        dock,
        radius,
        Stroke::new(
            1.0_f32,
            if settings.effective_glass() {
                Color32::from_white_alpha(170)
            } else {
                palette.border
            },
        ),
    );
    let gap = settings.icon_spacing * scale;
    let mut cursor = -length / 2.0 + 9.0 * scale;
    for (i, icon) in [Icon::Sliders, Icon::Gear, Icon::Sun]
        .into_iter()
        .enumerate()
    {
        let side = if i == 1 {
            magnified * scale
        } else {
            size * scale
        };
        let at = cursor + side / 2.0;
        let zoom_offset = (side - size * scale).max(0.0) / 2.0;
        let inward = match settings.dock_edge {
            DockEdge::Top => vec2(0.0, zoom_offset),
            DockEdge::Bottom => vec2(0.0, -zoom_offset),
            DockEdge::Left => vec2(zoom_offset, 0.0),
            DockEdge::Right => vec2(-zoom_offset, 0.0),
        };
        let c = center
            + if vertical {
                vec2(0.0, at)
            } else {
                vec2(at, 0.0)
            }
            + inward;
        let tile = Rect::from_center_size(c, vec2(side, side));
        if i == 1 {
            let artwork = icon_tile(&painter, tile, settings.icon_shape, light, 1.0);
            settings_app_icon(&painter, artwork, light, IconShape::Native);
        } else {
            let fill = if i == 0 {
                Color32::from_rgb(56, 117, 194)
            } else {
                Color32::from_rgb(38, 139, 122)
            };
            painter.rect_filled(tile, settings.icon_shape.radius(side), fill);
            if side >= 23.0 {
                glyph(&painter, c, icon, Color32::WHITE);
            }
        }
        cursor += side + gap;
        if i == 1 && settings.indicator_style != crate::settings::IndicatorStyle::None {
            let dot = match settings.dock_edge {
                DockEdge::Top => pos2(c.x, dock.top() + 3.0),
                DockEdge::Bottom => pos2(c.x, dock.bottom() - 3.0),
                DockEdge::Left => pos2(dock.left() + 3.0, c.y),
                DockEdge::Right => pos2(dock.right() - 3.0, c.y),
            };
            use crate::settings::IndicatorStyle;
            match settings.indicator_style {
                IndicatorStyle::Bars => {
                    let size = if vertical {
                        vec2(3.0, 12.0)
                    } else {
                        vec2(12.0, 3.0)
                    };
                    painter.rect_filled(Rect::from_center_size(dot, size), 1.5, palette.accent);
                }
                IndicatorStyle::Glow => {
                    painter.circle_filled(dot, 6.0, palette.accent.gamma_multiply(0.3));
                    painter.circle_filled(dot, 2.5, palette.accent);
                }
                _ => {
                    painter.circle_filled(dot, 2.0, palette.accent);
                }
            }
        }
    }
    msg(
        ui,
        p,
        "Illustrative preview · desktop blur and running apps may differ.",
    );
}

pub(super) fn appearance_tab(ui: &mut Ui, p: Palette, next: &mut Settings, monitors: usize) {
    let id = Id::new("desktop-subpage");
    let mut page = ui
        .ctx()
        .data_mut(|d| d.get_temp::<DesktopPage>(id).unwrap_or_default());
    if page != DesktopPage::Home && ui.button("‹ Desktop & Dock").clicked() {
        page = DesktopPage::Home;
    }
    let previous = ui
        .ctx()
        .data_mut(|d| d.get_temp::<DesktopPage>(id).unwrap_or_default());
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
        DesktopPage::Home => {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(vec2(82.0, 82.0), Sense::hover());
                if !paint_themed_settings_icon(ui.painter(), rect, p, true) {
                    ui.painter().rect_filled(rect, 18.0, p.tile);
                    glyph(ui.painter(), rect.center(), Icon::Gear, p.text);
                }
                ui.label(
                    RichText::new("Desktop & Dock")
                        .size(28.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new("Customize your desktop, dock, and application experience.")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(12.0);
            });
            for (target, label, icon) in [
                (DesktopPage::Personalization, "Personalization", Icon::Sun),
                (DesktopPage::DockIcons, "Dock & Icons", Icon::Sliders),
                (DesktopPage::Motion, "Motion & Performance", Icon::Refresh),
                (DesktopPage::Contents, "Dock Contents", Icon::Gear),
                (DesktopPage::Launcher, "Launcher", Icon::Chevron),
                (DesktopPage::Display, "Display & Position", Icon::Sliders),
            ] {
                if settings_nav_row(ui, p, label, icon) {
                    page = target;
                    ui.ctx().request_repaint();
                }
            }
        }
        DesktopPage::Personalization => {
            settings_card(ui, p, "Personalization", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.theme,
                    factory_settings().theme,
                    "Color theme",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut next.theme, Theme::System, "System");
                    ui.selectable_value(&mut next.theme, Theme::Light, "Light");
                    ui.selectable_value(&mut next.theme, Theme::Dark, "Dark");
                });
                ui.spacing_mut().slider_width = (ui.available_width() - 85.0).clamp(72.0, 300.0);
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_style,
                    factory_settings().dock_style,
                    "Dock style",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut next.dock_style, DockStyle::Classic, "Classic shelf");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Modern, "Modern");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Retro, "Retro");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Glass, "Glass");
                });
                let modern = next.dock_style == DockStyle::Modern;
                resettable_switch(
                    ui,
                    p,
                    &mut next.control_center_blur,
                    factory_settings().control_center_blur,
                    "Frosted glass for flyouts",
                )
                .on_hover_text(
                    "Windows acrylic for Control Center and Notifications, with a tinted fallback.",
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.opacity,
                    factory_settings().opacity,
                    "Dock opacity",
                );
                ui.add(Slider::new(&mut next.opacity, crate::settings::OPACITY).suffix("%"));
                CollapsingHeader::new("Advanced appearance").show(ui, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.classic_settings_ui,
                        factory_settings().classic_settings_ui,
                        "Settings layout",
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut next.classic_settings_ui, false, "Modern");
                        ui.selectable_value(&mut next.classic_settings_ui, true, "Classic");
                    });
                    ui.add_enabled_ui(modern, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.liquid_glass,
                            factory_settings().liquid_glass,
                            "Liquid Glass highlights",
                        );
                    });
                    ui.add_enabled_ui(!modern, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.classic_reflections,
                            factory_settings().classic_reflections,
                            "Classic icon reflections",
                        );
                    });
                    ui.add_enabled_ui(
                        matches!(next.dock_style, DockStyle::Modern | DockStyle::Glass),
                        |ui| {
                            resettable_switch(
                                ui,
                                p,
                                &mut next.adaptive_glass,
                                factory_settings().adaptive_glass,
                                "Adaptive glass tint",
                            );
                        },
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.custom_tint,
                        factory_settings().custom_tint,
                        "Custom dock tint",
                    );
                    ui.add_enabled_ui(next.custom_tint, |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.tint,
                            factory_settings().tint,
                            "Tint color",
                        );
                        ui.color_edit_button_srgb(&mut next.tint);
                    });
                    setting_heading(
                        ui,
                        p,
                        &mut next.dock_roundness,
                        factory_settings().dock_roundness,
                        "Corner roundness",
                    );
                    ui.add_enabled(
                        modern,
                        Slider::new(&mut next.dock_roundness, crate::settings::DOCK_ROUNDNESS)
                            .suffix("%"),
                    );
                });
                dock_appearance_preview(ui, p, next);
            });
        }
        DesktopPage::DockIcons => {
            settings_card(ui, p, "Dock & Icons", |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 85.0).clamp(72.0, 300.0);
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_shape,
                    factory_settings().icon_shape,
                    "Icon shape",
                );
                ui.horizontal_wrapped(|ui| {
                    for shape in IconShape::ALL {
                        ui.selectable_value(&mut next.icon_shape, shape, shape.label());
                    }
                });
                ui.separator();
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_size,
                    factory_settings().icon_size,
                    "Icon size",
                );
                ui.add(
                    Slider::new(&mut next.icon_size, crate::settings::ICON_SIZE)
                        .integer()
                        .suffix(" px"),
                );
                next.ensure_dock_fit();
                let minimum_height = next.minimum_dock_height();
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_size,
                    factory_settings().dock_size.max(minimum_height),
                    "Dock height",
                );
                ui.add(
                    Slider::new(&mut next.dock_size, minimum_height..=99.0)
                        .integer()
                        .suffix(" px"),
                );
                msg(ui, p, "The dock stays tall enough to fit its icons.");
                if ui.button("Fit dock to icons").clicked() {
                    next.dock_size = 40.0_f32.max(minimum_height);
                }
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_spacing,
                    factory_settings().icon_spacing,
                    "Icon spacing",
                );
                ui.add(
                    Slider::new(&mut next.icon_spacing, crate::settings::ICON_SPACING)
                        .integer()
                        .suffix(" px"),
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.magnification,
                    factory_settings().magnification,
                    "Hover magnification",
                );
                ui.add(
                    Slider::new(&mut next.magnification, crate::settings::MAGNIFICATION)
                        .step_by(0.05)
                        .max_decimals(2)
                        .suffix("×"),
                );
                dock_appearance_preview(ui, p, next);
            });
        }
        DesktopPage::Motion => {
            settings_card(ui, p, "Motion & Performance", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.low_resource_mode,
                    factory_settings().low_resource_mode,
                    "Low-resource mode",
                );
                msg(ui, p, "Pause decorative motion, live previews and native acrylic; poll background audio, radio and power state less often. Taskbar protection stays enabled.");
                let current = if !next.animations {
                    0u8
                } else if next.reduced_motion {
                    1
                } else {
                    2
                };
                let mut choice = current;
                let defaults = factory_settings();
                let default_choice = if !defaults.animations {
                    0
                } else if defaults.reduced_motion {
                    1
                } else {
                    2
                };
                setting_heading(ui, p, &mut choice, default_choice, "Animation level");
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut choice, 0, "Off");
                    ui.selectable_value(&mut choice, 1, "Reduced");
                    ui.selectable_value(&mut choice, 2, "Full");
                });
                if choice != current {
                    next.animations = choice != 0;
                    next.reduced_motion = choice == 1;
                }
                ui.add_enabled_ui(
                    next.animations && !next.reduced_motion && !next.low_resource_mode,
                    |ui| {
                        use crate::settings::AnimationProfile::*;
                        setting_heading(
                            ui,
                            p,
                            &mut next.animation_profile,
                            factory_settings().animation_profile,
                            "Motion profile",
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (profile, name) in [
                                (Fast, "Fast"),
                                (Smooth, "Smooth"),
                                (Playful, "Playful"),
                                (Minimal, "Minimal"),
                            ] {
                                ui.selectable_value(&mut next.animation_profile, profile, name);
                            }
                        });
                    },
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.live_previews,
                    factory_settings().live_previews,
                    "Live window previews",
                );
                CollapsingHeader::new("Advanced performance").show(ui, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.battery_saver_mode,
                        factory_settings().battery_saver_mode,
                        "Reduce motion in Windows battery saver",
                    );
                    ui.add_enabled_ui(settings_motion_enabled(next), |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.animation_speed,
                            factory_settings().animation_speed,
                            "Animation speed",
                        );
                        ui.add(Slider::new(&mut next.animation_speed, 0.5..=2.0).suffix("×"));
                        resettable_switch(
                            ui,
                            p,
                            &mut next.launch_bounce,
                            factory_settings().launch_bounce,
                            "Launch bounce",
                        );
                        resettable_switch(
                            ui,
                            p,
                            &mut next.minimize_feedback,
                            factory_settings().minimize_feedback,
                            "Minimize feedback animation",
                        );
                    });
                    resettable_switch(
                        ui,
                        p,
                        &mut next.compact_rendering,
                        factory_settings().compact_rendering,
                        "Compact rendering",
                    )
                    .on_hover_text("Reduces GPU work by rendering only the dock and open panel.");
                });
            });
        }
        DesktopPage::Contents => {
            settings_card(ui, p, "Dock Contents", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_running,
                    factory_settings().show_running,
                    "Show unpinned running apps",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_recent_apps,
                    factory_settings().show_recent_apps,
                    "Recent applications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.folder_stacks,
                    factory_settings().folder_stacks,
                    "Pinned folder stacks",
                );
                ui.add_enabled_ui(next.folder_stacks, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.folder_stack_list,
                        factory_settings().folder_stack_list,
                        "Folder list instead of grid",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.spring_loaded_folders,
                        factory_settings().spring_loaded_folders,
                        "Open a folder when dragging files over its icon",
                    );
                });
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_recycle_bin,
                    factory_settings().show_recycle_bin,
                    "Recycle Bin",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_minimized_windows,
                    factory_settings().show_minimized_windows,
                    "Separate minimized windows",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_separators,
                    factory_settings().show_separators,
                    "Section separators",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.task_view_button,
                    factory_settings().task_view_button,
                    "Windows Task View shortcut",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.application_overview,
                    factory_settings().application_overview,
                    "Show window picker for apps with multiple windows",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.double_click_minimize,
                    factory_settings().double_click_minimize,
                    "Double-click to minimize all app windows",
                );
            });
            settings_card(ui, p, "Indicators & status", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.indicator_style,
                    factory_settings().indicator_style,
                    "Running indicator",
                );
                ui.horizontal_wrapped(|ui| {
                    use crate::settings::IndicatorStyle::*;
                    for (style, label) in [
                        (Automatic, "Auto"),
                        (Dots, "Dots"),
                        (Bars, "Bars"),
                        (Glow, "Glow"),
                        (None, "None"),
                    ] {
                        ui.selectable_value(&mut next.indicator_style, style, label);
                    }
                });
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_tooltips,
                    factory_settings().show_tooltips,
                    "App name tooltips",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_clock,
                    factory_settings().show_clock,
                    "Show clock",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_media,
                    factory_settings().show_media,
                    "Show media player in dock",
                );
                msg(
                    ui,
                    p,
                    "When off, playback controls appear in Control Center.",
                );
                ui.add_enabled_ui(next.show_clock, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.clock_24h,
                        factory_settings().clock_24h,
                        "Time format",
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut next.clock_24h, false, "12-hour");
                        ui.selectable_value(&mut next.clock_24h, true, "24-hour");
                    });
                });
                resettable_switch(ui, p, &mut next.show_widgets, factory_settings().show_widgets, "Show Windows Widgets button")
                        .on_hover_text("Reserves space for Windows Widgets when the Windows taskbar Widgets setting is enabled.");
            });
        }
        DesktopPage::Launcher => {
            settings_card(ui, p, "Launcher", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.quick_calculator,
                    factory_settings().quick_calculator,
                    "Calculator and unit conversions",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.quick_commands,
                    factory_settings().quick_commands,
                    "Quick system commands",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.recent_documents,
                    factory_settings().recent_documents,
                    "Recent documents from Windows",
                );
            });
        }
        DesktopPage::Display => {
            settings_card(ui, p, "Display & Position", |ui| {
                let previous = if next.intelligent_hide {
                    1u8
                } else if next.avoid_window_overlap {
                    2
                } else {
                    0
                };
                let mut policy = previous;
                let defaults = factory_settings();
                let default_policy = if defaults.intelligent_hide {
                    1
                } else if defaults.avoid_window_overlap {
                    2
                } else {
                    0
                };
                setting_heading(ui, p, &mut policy, default_policy, "Dock visibility");
                ui.radio_value(&mut policy, 0, "Keep dock visible");
                ui.radio_value(&mut policy, 1, "Auto-hide when overlapped");
                ui.radio_value(&mut policy, 2, "Reserve entire screen edge");
                if policy != previous {
                    next.intelligent_hide = policy == 1;
                    next.avoid_window_overlap = policy == 2;
                }
                resettable_switch(
                    ui,
                    p,
                    &mut next.fullscreen_hide,
                    factory_settings().fullscreen_hide,
                    "Hide over fullscreen apps",
                );
                if next.intelligent_hide || next.fullscreen_hide {
                    CollapsingHeader::new("Hide and reveal timing").show(ui, |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.reveal_delay_ms,
                            factory_settings().reveal_delay_ms,
                            "Reveal delay",
                        );
                        ui.add(Slider::new(&mut next.reveal_delay_ms, 0..=1000).suffix(" ms"));
                        setting_heading(
                            ui,
                            p,
                            &mut next.hide_delay_ms,
                            factory_settings().hide_delay_ms,
                            "Hide delay",
                        );
                        ui.add(Slider::new(&mut next.hide_delay_ms, 0..=1500).suffix(" ms"));
                    });
                }
            });
            settings_card(ui, p, "Display & position", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.remember_display_positions,
                    factory_settings().remember_display_positions,
                    "Remember position for each display",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Display");
                    ComboBox::from_id_salt("display_pref")
                        .selected_text(format!("Display {}", next.monitor + 1))
                        .show_ui(ui, |ui| {
                            for n in 0..monitors.max(1) {
                                let suffix = if n == 0 { " (primary)" } else { "" };
                                ui.selectable_value(
                                    &mut next.monitor,
                                    n,
                                    format!("Display {}{suffix}", n + 1),
                                );
                            }
                        });
                });
                ui.label("Screen edge");
                ui.horizontal_wrapped(|ui| {
                    for edge in DockEdge::ALL {
                        if ui
                            .selectable_label(next.dock_edge == edge, edge.label())
                            .clicked()
                        {
                            next.dock_edge = edge;
                            (next.dock_x, next.dock_y) = edge.anchor(0.5);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset dock position").clicked() {
                        next.dock_edge = DockEdge::Bottom;
                        (next.dock_x, next.dock_y) = DockEdge::Bottom.anchor(0.5);
                    }
                    if ui.button("Reset Desktop & Dock preferences").clicked() {
                        reset_appearance(next);
                    }
                });
                dock_appearance_preview(ui, p, next);
            });
        }
    }
    if page != previous {
        ui.ctx().data_mut(|d| d.insert_temp(transition, now));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, page));
}
