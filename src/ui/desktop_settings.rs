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
    next.magnification_radius = d.magnification_radius;
    next.smooth_dock_resize = d.smooth_dock_resize;
    next.smooth_app_focus = d.smooth_app_focus;
    next.dock_shadow = d.dock_shadow;
    next.dock_glass_blur = d.dock_glass_blur;
    next.glass_transparency = d.glass_transparency;
    next.drag_to_remove = d.drag_to_remove;
    next.drag_remove_distance = d.drag_remove_distance;
    next.resize_from_dock = d.resize_from_dock;
    next.recent_app_limit = d.recent_app_limit;
    next.folder_stack_fan = d.folder_stack_fan;
    next.animated_stacks = d.animated_stacks;
    next.reveal_sensitivity = d.reveal_sensitivity;
    next.foreground_only_hide = d.foreground_only_hide;
    next.cursor_display_only = d.cursor_display_only;
    next.quiet_fullscreen = d.quiet_fullscreen;
    next.recent_jump_lists = d.recent_jump_lists;
    next.desktop_reveal_action = d.desktop_reveal_action;
    next.focus_indicator = d.focus_indicator;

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
    next.dock_display_count = d.dock_display_count;
    next.extra_displays = d.extra_displays;
    next.extra_display_profiles = d.extra_display_profiles;
    next.per_display_windows = d.per_display_windows;
    next.app_rules = d.app_rules;
    next.custom_indicator_color = d.custom_indicator_color;
    next.indicator_color = d.indicator_color;
    next.dedicated_tray = d.dedicated_tray;
    next.current_desktop_only = d.current_desktop_only;
    next.gaming_optimization = d.gaming_optimization;
    next.preview_delay_ms = d.preview_delay_ms;
    next.launcher_default_filter = d.launcher_default_filter;
    next.recent_document_limit = d.recent_document_limit;
    next.ensure_dock_fit();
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
            let indicator = if settings.custom_indicator_color {
                let [r, g, b] = settings.indicator_color;
                Color32::from_rgb(r, g, b)
            } else {
                palette.accent
            };
            match settings.indicator_style {
                IndicatorStyle::Bars => {
                    let size = if vertical {
                        vec2(3.0, 12.0)
                    } else {
                        vec2(12.0, 3.0)
                    };
                    painter.rect_filled(Rect::from_center_size(dot, size), 1.5, indicator);
                }
                IndicatorStyle::Glow => {
                    painter.circle_filled(dot, 6.0, indicator.gamma_multiply(0.3));
                    painter.circle_filled(dot, 2.5, indicator);
                }
                _ => {
                    painter.circle_filled(dot, 2.0, indicator);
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

pub(super) fn appearance_tab(
    ui: &mut Ui,
    p: Palette,
    next: &mut Settings,
    monitors: usize,
    out: &mut Vec<Command>,
) {
    let page = section_navigation(
        ui,
        p,
        SettingsTab::Appearance,
        catalog::DESKTOP,
        settings_motion_enabled(next),
    );
    match page {
        DesktopPage::Home => {}
        DesktopPage::Personalization => {
            settings_card(ui, p, "Appearance", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.theme,
                    factory_settings().theme,
                    "Color theme",
                );
                ui.horizontal_wrapped(|ui| {
                    settings_chip_value(ui, p, &mut next.theme, Theme::System, "System");
                    settings_chip_value(ui, p, &mut next.theme, Theme::Light, "Light");
                    settings_chip_value(ui, p, &mut next.theme, Theme::Dark, "Dark");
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
                    settings_chip_value(
                        ui,
                        p,
                        &mut next.dock_style,
                        DockStyle::Classic,
                        "Classic shelf",
                    );
                    settings_chip_value(ui, p, &mut next.dock_style, DockStyle::Modern, "Modern");
                    settings_chip_value(ui, p, &mut next.dock_style, DockStyle::Retro, "Retro");
                    settings_chip_value(ui, p, &mut next.dock_style, DockStyle::Glass, "Glass");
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
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_shadow,
                    factory_settings().dock_shadow,
                    "Dock shadow",
                );
                ui.add(
                    Slider::new(&mut next.dock_shadow, crate::settings::EFFECT_PERCENT).suffix("%"),
                );
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.dock_glass_blur,
                    factory_settings().dock_glass_blur,
                    "Native frosted glass",
                    "Use Windows desktop acrylic when available in the Glass style.",
                    Some(Icon::Sun),
                );
                ui.add_enabled_ui(next.dock_glass_blur, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.glass_transparency,
                        factory_settings().glass_transparency,
                        "Glass transparency",
                    );
                    ui.add(
                        Slider::new(
                            &mut next.glass_transparency,
                            crate::settings::EFFECT_PERCENT,
                        )
                        .suffix("%"),
                    );
                });
                CollapsingHeader::new("Advanced appearance").show(ui, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.classic_settings_ui,
                        factory_settings().classic_settings_ui,
                        "Settings layout",
                    );
                    ui.horizontal_wrapped(|ui| {
                        settings_chip_value(ui, p, &mut next.classic_settings_ui, false, "Modern");
                        settings_chip_value(ui, p, &mut next.classic_settings_ui, true, "Classic");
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
                    ui.add_enabled_ui(!next.dock_edge.vertical(), |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.classic_reflections,
                            factory_settings().classic_reflections,
                            "Icon reflections (horizontal dock)",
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
            });
            settings_card(ui, p, "", |ui| dock_appearance_preview(ui, p, next));
        }
        DesktopPage::DockIcons => {
            settings_card(ui, p, "Icon shape and proportions", |ui| {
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
                        settings_chip_value(ui, p, &mut next.icon_shape, shape, shape.label());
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
            });
            settings_card(ui, p, "Icon behavior", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.magnification_radius,
                    factory_settings().magnification_radius,
                    "Magnification radius",
                );
                ui.add(
                    Slider::new(
                        &mut next.magnification_radius,
                        crate::settings::MAGNIFICATION_RADIUS,
                    )
                    .step_by(0.1)
                    .suffix(" icons"),
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.focus_indicator,
                    factory_settings().focus_indicator,
                    "Highlight focused application",
                );
                resettable_detail_switch(ui, p, &mut next.resize_from_dock, factory_settings().resize_from_dock,
                    "Resize directly from dock", "Drag the divider beside the status controls to resize icons and dock thickness.", Some(Icon::Sliders));
                resettable_detail_switch(ui, p, &mut next.drag_to_remove, factory_settings().drag_to_remove,
                    "Drag to unpin", "Drag a pinned app away from the dock to remove its shortcut. The app is not uninstalled.", None);
                ui.add_enabled_ui(next.drag_to_remove, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.drag_remove_distance,
                        factory_settings().drag_remove_distance,
                        "Unpin distance",
                    );
                    ui.add(
                        Slider::new(
                            &mut next.drag_remove_distance,
                            crate::settings::DRAG_REMOVE_DISTANCE,
                        )
                        .step_by(0.1)
                        .suffix(" icons"),
                    );
                });
            });
            settings_card(ui, p, "Colors and indicators", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.custom_tint,
                    factory_settings().custom_tint,
                    "Custom dock tint",
                );
                ui.add_enabled_ui(next.custom_tint, |ui| {
                    setting_heading(ui, p, &mut next.tint, factory_settings().tint, "Tint color");
                    ui.color_edit_button_srgb(&mut next.tint);
                });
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
                        settings_chip_value(ui, p, &mut next.indicator_style, style, label);
                    }
                });
                resettable_switch(
                    ui,
                    p,
                    &mut next.custom_indicator_color,
                    factory_settings().custom_indicator_color,
                    "Custom running indicator color",
                );
                ui.add_enabled_ui(next.custom_indicator_color, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.indicator_color,
                        factory_settings().indicator_color,
                        "Indicator color",
                    );
                    ui.color_edit_button_srgb(&mut next.indicator_color);
                });
            });
            settings_card(ui, p, "Custom app icons", |ui| app_rules(ui, p, next, true));
            settings_card(ui, p, "", |ui| dock_appearance_preview(ui, p, next));
        }
        DesktopPage::Motion => {
            settings_card(ui, p, "Performance and animation", |ui| {
                resettable_detail_switch(
                    ui, p, &mut next.low_resource_mode, factory_settings().low_resource_mode,
                    "Low-resource mode",
                    "Pause decorative motion, live previews and native acrylic; poll background services less often. Taskbar protection stays enabled.",
                    Some(Icon::Power),
                );
                ui.separator();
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
                    settings_chip_value(ui, p, &mut choice, 0, "Off");
                    settings_chip_value(ui, p, &mut choice, 1, "Reduced");
                    settings_chip_value(ui, p, &mut choice, 2, "Full");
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
                                settings_chip_value(
                                    ui,
                                    p,
                                    &mut next.animation_profile,
                                    profile,
                                    name,
                                );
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
                ui.separator();
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.gaming_optimization,
                    factory_settings().gaming_optimization,
                    "Gaming optimization",
                    "Reduce animation and preview work while a fullscreen application is active.",
                    Some(Icon::Power),
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.preview_delay_ms,
                    factory_settings().preview_delay_ms,
                    "Window preview hover delay",
                );
                ui.add(
                    Slider::new(
                        &mut next.preview_delay_ms,
                        crate::settings::PREVIEW_DELAY_MS,
                    )
                    .suffix(" ms"),
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.quiet_fullscreen,
                    factory_settings().quiet_fullscreen,
                    "Quiet notifications during fullscreen",
                );
                ui.add_enabled_ui(settings_motion_enabled(next), |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.smooth_dock_resize,
                        factory_settings().smooth_dock_resize,
                        "Animate dock expansion and contraction",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.smooth_app_focus,
                        factory_settings().smooth_app_focus,
                        "Animate application focus changes",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.animated_stacks,
                        factory_settings().animated_stacks,
                        "Animate folder stacks",
                    );
                });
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
                            "Animate window toward dock icon",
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
            settings_card(ui, p, "Applications and dock items", |ui| {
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
                ui.add_enabled_ui(next.show_recent_apps, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.recent_app_limit,
                        factory_settings().recent_app_limit,
                        "Recent application limit",
                    );
                    ui.add(Slider::new(
                        &mut next.recent_app_limit,
                        crate::settings::RECENT_LIMIT,
                    ));
                });
                resettable_detail_switch(ui, p, &mut next.recent_jump_lists, factory_settings().recent_jump_lists,
                    "Application recent destinations", "Read supported Windows Jump List recent documents on demand; custom tasks and pinned items are not exposed.", Some(Icon::Window));
                resettable_switch(
                    ui,
                    p,
                    &mut next.desktop_reveal_action,
                    factory_settings().desktop_reveal_action,
                    "Show desktop in dock menu",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.folder_stacks,
                    factory_settings().folder_stacks,
                    "Pinned folder stacks",
                );
                ui.add_enabled_ui(next.folder_stacks, |ui| {
                    let mut layout = if next.folder_stack_list {
                        1u8
                    } else if next.folder_stack_fan {
                        2
                    } else {
                        0
                    };
                    setting_heading(ui, p, &mut layout, 0, "Folder stack layout");
                    ui.horizontal_wrapped(|ui| {
                        settings_chip_value(ui, p, &mut layout, 0, "Grid");
                        settings_chip_value(ui, p, &mut layout, 1, "List");
                        settings_chip_value(ui, p, &mut layout, 2, "Fan");
                    });
                    next.folder_stack_list = layout == 1;
                    next.folder_stack_fan = layout == 2;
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
            settings_card(ui, p, "Application rules", |ui| {
                app_rules(ui, p, next, false)
            });
            settings_card(ui, p, "Virtual desktops and tray", |ui| {
                resettable_detail_switch(ui, p, &mut next.current_desktop_only, factory_settings().current_desktop_only,
                    "Only windows on the current virtual desktop", "Pinned apps stay available. Windows on other desktops are hidden when Windows reports their desktop.", Some(Icon::Sliders));
                resettable_detail_switch(ui, p, &mut next.dedicated_tray, factory_settings().dedicated_tray,
                    "Dedicated system tray", "Show system status, quick controls and your chosen app shortcuts in a separate panel.", Some(Icon::Sliders));
            });
            settings_card(ui, p, "Indicators & status", |ui| {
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
            settings_card(ui, p, "Search and quick actions", |ui| {
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.quick_calculator,
                    factory_settings().quick_calculator,
                    "Calculator and unit conversions",
                    "Calculate expressions directly in the launcher.",
                    Some(Icon::Sliders),
                );
                ui.separator();
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.quick_commands,
                    factory_settings().quick_commands,
                    "Quick system commands",
                    "Find supported system actions in launcher search.",
                    Some(Icon::Chevron),
                );
                ui.separator();
                resettable_detail_switch(
                    ui,
                    p,
                    &mut next.recent_documents,
                    factory_settings().recent_documents,
                    "Recent documents from Windows",
                    "Include your recent files in launcher results.",
                    Some(Icon::Refresh),
                );
            });
            settings_card(ui, p, "Search preferences", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.launcher_default_filter,
                    factory_settings().launcher_default_filter,
                    "Default search filter",
                );
                ui.horizontal_wrapped(|ui| {
                    for (value, label) in [(0, "All"), (1, "Apps"), (2, "Files")] {
                        settings_chip_value(ui, p, &mut next.launcher_default_filter, value, label);
                    }
                });
                ui.add_enabled_ui(next.recent_documents, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.recent_document_limit,
                        factory_settings().recent_document_limit,
                        "Maximum recent documents",
                    );
                    ui.add(Slider::new(
                        &mut next.recent_document_limit,
                        crate::settings::RECENT_LIMIT,
                    ));
                });
            });
            if settings_nav_row(
                ui,
                p,
                catalog::label(catalog::GENERAL, GeneralPage::Shortcuts),
                NavIcon::Sliders,
            ) {
                open_settings_link(ui.ctx(), SettingsTab::System, GeneralPage::Shortcuts);
            }
        }
        DesktopPage::Display => {
            let displays = display_info(ui.ctx());
            settings_card(ui, p, "Connected displays", |ui| {
                if displays.is_empty() {
                    msg(
                        ui,
                        p,
                        &format!(
                            "{} display(s) detected. Refresh to update display details.",
                            monitors
                        ),
                    );
                }
                for (index, display) in displays.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{}", index + 1))
                                .strong()
                                .size(19.0)
                                .color(p.accent),
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}{}",
                                    display.label,
                                    if display.primary { " (primary)" } else { "" }
                                ))
                                .strong()
                                .color(p.text),
                            );
                            msg(
                                ui,
                                p,
                                &format!(
                                    "{} × {} · {}% scaling",
                                    display.width, display.height, display.scale
                                ),
                            );
                        });
                    });
                    ui.separator();
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Identify displays").clicked() {
                        out.push(Command::IdentifyDisplays);
                    }
                    if ui.button("Refresh displays").clicked() {
                        out.push(Command::RefreshDisplays);
                    }
                });
            });
            settings_card(ui, p, "Multiple displays", |ui| {
                msg(
                    ui,
                    p,
                    &format!(
                        "{} connected display(s). CleanDock supports up to three.",
                        monitors
                    ),
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_display_count,
                    factory_settings().dock_display_count,
                    "Number of docks",
                );
                ui.horizontal_wrapped(|ui| {
                    for (count, label) in [(1, "One"), (2, "Two"), (3, "Three")] {
                        settings_chip_value(ui, p, &mut next.dock_display_count, count, label);
                    }
                });
                ui.add_enabled_ui(next.dock_display_count > 1, |ui| {
                    resettable_detail_switch(ui, p, &mut next.per_display_windows, factory_settings().per_display_windows,
                        "Show running windows on their own display", "Pinned apps are shared; running window groups follow their display.", Some(Icon::Sliders));
                    resettable_detail_switch(ui, p, &mut next.cursor_display_only, factory_settings().cursor_display_only,
                        "Only show dock on cursor display", "Applies to configured docks. The main dock remains available if the pointer is on a display without one. Screen-edge reservation is disabled.", None);
                    let extras: Vec<_> = displays.iter().enumerate().filter(|(index,_)| *index != next.monitor)
                        .take(usize::from(next.dock_display_count.saturating_sub(1))).collect();
                    for slot in 0..usize::from(next.dock_display_count.saturating_sub(1)) {
                        let device = extras.get(slot).map(|(_,d)| d.device.as_str()).unwrap_or("");
                        let mut placement = next.extra_placement(device, slot);
                        let before = placement;
                        ui.separator();
                        let title = extras.get(slot).map(|(index,d)| format!("Display {} · {}", index + 1, d.label))
                            .unwrap_or_else(|| format!("Additional dock {} (not connected)", slot + 1));
                        ui.label(RichText::new(title).strong().color(p.text));
                        ui.horizontal_wrapped(|ui| {
                            for edge in DockEdge::ALL {
                                settings_chip_value(ui, p, &mut placement.edge, edge, edge.label());
                            }
                        });
                        ui.label("Position along edge");
                        ui.add(Slider::new(&mut placement.alignment, 0.0..=1.0).show_value(false));
                        if placement != before { next.set_extra_placement(device, slot, placement); }
                    }
                });
                msg(ui, p, "Extra docks follow connected displays and overlay the desktop. Only the main dock reserves Windows work area.");
            });
            settings_card(ui, p, "Visibility and screen space", |ui| {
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
                settings_choice(
                    ui,
                    p,
                    &mut policy,
                    0,
                    "Keep dock visible",
                    "Keep the dock on screen when you use other apps.",
                );
                settings_choice(
                    ui,
                    p,
                    &mut policy,
                    1,
                    "Auto-hide when overlapped",
                    "Hide the dock when windows overlap it, and reveal it at the edge.",
                );
                settings_choice(
                    ui,
                    p,
                    &mut policy,
                    2,
                    "Reserve entire screen edge",
                    "Keep maximized windows away from the dock.",
                );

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
                    resettable_switch(
                        ui,
                        p,
                        &mut next.foreground_only_hide,
                        factory_settings().foreground_only_hide,
                        "Only hide for the foreground app",
                    );
                    CollapsingHeader::new("Hide and reveal timing").show(ui, |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.reveal_sensitivity,
                            factory_settings().reveal_sensitivity,
                            "Edge reveal sensitivity",
                        );
                        ui.add(
                            Slider::new(
                                &mut next.reveal_sensitivity,
                                crate::settings::EDGE_SENSITIVITY,
                            )
                            .suffix(" px"),
                        );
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
            settings_card(ui, p, "Screen placement", |ui| {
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
                                    displays
                                        .get(n)
                                        .map(|d| format!("{} · {}{suffix}", n + 1, d.label))
                                        .unwrap_or_else(|| format!("Display {}{suffix}", n + 1)),
                                );
                            }
                        });
                });
                ui.label("Screen edge");
                ui.horizontal_wrapped(|ui| {
                    for edge in DockEdge::ALL {
                        if settings_chip(ui, p, next.dock_edge == edge, edge.label()) {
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
                    if ui
                        .button(format!(
                            "Reset {} preferences",
                            SettingsTab::Appearance.label()
                        ))
                        .clicked()
                    {
                        reset_appearance(next);
                    }
                });
            });
            settings_card(ui, p, "", |ui| dock_appearance_preview(ui, p, next));
        }
    }
}

// Both pages edit the same rule list, keyed by executable rather than label.
fn app_rules(ui: &mut Ui, p: Palette, next: &mut Settings, icons: bool) {
    use crate::settings::AppRule;
    let id = ui.id().with(("app-rule-path", icons));
    let mut path = ui
        .ctx()
        .data_mut(|data| data.get_temp::<String>(id).unwrap_or_default());
    ui.horizontal_wrapped(|ui| {
        ComboBox::from_id_salt(("rule-add-pinned", icons))
            .selected_text("Add pinned app")
            .show_ui(ui, |ui| {
                for pin in &next.pinned {
                    if next.app_rule(&pin.path).is_none()
                        && ui.button(display_name(&pin.path)).clicked()
                    {
                        path = pin.path.to_string_lossy().into_owned();
                        ui.close_menu();
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut path)
                .hint_text("Application executable path")
                .desired_width((ui.available_width() - 64.0).max(80.0)),
        );
        let candidate = PathBuf::from(path.trim().trim_matches('"'));
        if ui
            .add_enabled(
                !candidate.as_os_str().is_empty()
                    && (candidate.is_absolute()
                        || next.pinned.iter().any(|pin| pin.path == candidate))
                    && next.app_rule(&candidate).is_none()
                    && next.app_rules.len() < 128,
                Button::new("Add"),
            )
            .clicked()
        {
            next.app_rules.push(AppRule {
                app: candidate,
                ..AppRule::default()
            });
            path.clear();
        }
    });
    ui.ctx().data_mut(|data| data.insert_temp(id, path));
    if icons {
        msg(ui, p, "Choose a local .ico or .png file. If it is missing or unreadable, the normal app icon is used.");
    } else {
        msg(ui, p, "Rules affect every dock. Hidden apps are not unpinned. Only opt in to file drops for applications that support opening files.");
    }
    let mut remove = None;
    for (index, rule) in next.app_rules.iter_mut().enumerate() {
        ui.push_id(("application-rule", key_of(&rule.app)), |ui| {
            CollapsingHeader::new(display_name(&rule.app)).show(ui, |ui| {
                msg(ui, p, &rule.app.to_string_lossy());
                if icons {
                    let mut icon = rule.icon.to_string_lossy().into_owned();
                    if ui
                        .add(TextEdit::singleline(&mut icon).hint_text("C:\\Icons\\app.ico"))
                        .changed()
                    {
                        rule.icon = PathBuf::from(icon.trim_matches('"'));
                    }
                    if ui.button("Use original icon").clicked() {
                        rule.icon.clear();
                    }
                } else {
                    resettable_switch(
                        ui,
                        p,
                        &mut rule.hidden,
                        false,
                        "Hide this application from the dock",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut rule.separator_before,
                        false,
                        "Separator before app",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut rule.tray_shortcut,
                        false,
                        "Show shortcut in system tray",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut rule.accept_files,
                        false,
                        "Open dropped files with this app",
                    );
                    if ui.button("Remove rule").clicked() {
                        remove = Some(index);
                    }
                }
            });
        });
    }
    if let Some(index) = remove {
        next.app_rules.remove(index);
    }
}
