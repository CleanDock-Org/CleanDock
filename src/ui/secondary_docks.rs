//! Additional, independently positioned native viewport docks. No secondary
//! AppBar registration or Explorer changes: the root retains recovery ownership.
use super::*;
use crate::dock_features::{Visibility, VisibilityInput};
use crate::platform::monitors::Mon;
use windows::Win32::Foundation::RECT;

pub(super) struct SecondaryDock {
    order: Vec<String>,
    items: Vec<AnimItem>,
    generation: Option<u64>,
    filter: Option<isize>,
    offset: usize,
    visibility: Visibility,
    preview: preview::Preview,
    hwnd: HWND,
    last_rect: Option<RECT>,
    last_diameter: Option<i32>,
    acrylic: appearance::AcrylicBackdrop,
    length: Spring,
}
impl Default for SecondaryDock {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            items: Vec::new(),
            generation: None,
            filter: None,
            offset: 0,
            visibility: Visibility::default(),
            preview: preview::Preview::new(),
            hwnd: HWND::default(),
            last_rect: None,
            last_diameter: None,
            acrylic: Default::default(),
            length: Spring::at(0.0),
        }
    }
}

pub(super) struct SecondaryPanel {
    device: String,
    page: Page,
    input: PanelInput,
    anchor: RECT,
    edge: DockEdge,
    focus: bool,
    opened: Instant,
}

#[derive(Clone)]
enum DockIntent {
    Click(usize),
    Launch(usize),
    Pin(usize),
    Unpin(usize),
    Activate(isize),
    Minimize(isize),
    Close(isize),
    Context(usize),
    Recent(usize),
    ShowDesktop,
    Panel(Page),
    Settings,
    Drop(Option<usize>, PathBuf),
}

fn local_rect(r: RECT, scale: f32) -> Rect {
    Rect::from_min_size(
        Pos2::ZERO,
        vec2(
            (r.right - r.left) as f32 / scale,
            (r.bottom - r.top) as f32 / scale,
        ),
    )
}
fn physical_rect(r: Rect, origin: RECT, scale: f32) -> RECT {
    RECT {
        left: origin.left + (r.left() * scale).round() as i32,
        top: origin.top + (r.top() * scale).round() as i32,
        right: origin.left + (r.right() * scale).round() as i32,
        bottom: origin.top + (r.bottom() * scale).round() as i32,
    }
}
fn viewport_builder(title: &str, r: RECT, scale: f32) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_position([r.left as f32 / scale, r.top as f32 / scale])
        .with_inner_size(local_rect(r, scale).size())
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
}

fn hit_button(ui: &Ui, rect: Rect, id: Id, label: &str, fg: Color32) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if response.hovered() {
        ui.painter().rect_filled(rect, 9.0, fg.gamma_multiply(0.12));
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, 9.0, Stroke::new(1.0_f32, fg));
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

fn additional_indices(total: usize, primary: usize, count: u8) -> impl Iterator<Item = usize> {
    (0..total)
        .filter(move |index| *index != primary)
        .take(usize::from(
            count.clamp(1, crate::settings::MAX_DOCK_DISPLAYS) - 1,
        ))
}

pub(super) fn selected_monitors(monitors: &[Mon], primary: usize, count: u8) -> Vec<Mon> {
    additional_indices(monitors.len(), primary, count)
        .map(|index| monitors[index])
        .collect()
}

impl DockApp {
    pub(super) fn draw_secondary_docks(&mut self, ctx: &Context) {
        if self.safe_mode || self.settings.dock_display_count <= 1 {
            self.secondary_docks.clear();
            self.secondary_panel = None;
            return;
        }
        let monitors = selected_monitors(
            &self.monitors,
            self.settings.monitor,
            self.settings.dock_display_count,
        );
        let mut retained = HashMap::new();
        let foreground = appearance::foreground_bounds(self.hwnd);
        for (slot, mon) in monitors.iter().enumerate() {
            let name = mon.identity();
            let mut state = self.secondary_docks.remove(&name).unwrap_or_default();
            self.draw_secondary_dock(ctx, *mon, slot, &mut state, foreground);
            retained.insert(name, state);
        }
        // Dropping a vanished display closes its DWM preview. Unsubmitted egui
        // viewports are closed by eframe. No global taskbar state is changed.
        self.secondary_docks = retained;
        if self
            .secondary_panel
            .as_ref()
            .is_some_and(|panel| !self.secondary_docks.contains_key(&panel.device))
        {
            self.secondary_panel = None;
        }
        self.draw_secondary_panel(ctx);
        if !self.secondary_docks.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(
                if self.gaming_active || self.settings.low_resource_mode {
                    350
                } else {
                    120
                },
            ));
        }
    }

    pub(super) fn draw_display_identification(&mut self, ctx: &Context) {
        let Some(until) = self.identify_until else {
            return;
        };
        if Instant::now() >= until {
            self.identify_until = None;
            return;
        }
        for (index, mon) in self.monitors.iter().enumerate().take(16) {
            let scale = mon.scale();
            let screen = local_rect(mon.work, scale);
            let rect = Rect::from_center_size(
                screen.center(),
                vec2(
                    240.0_f32.min(screen.width()),
                    140.0_f32.min(screen.height()),
                ),
            );
            let location = physical_rect(rect, mon.work, scale);
            let identity = mon.identity();
            let title = format!("CleanDock identify {}", mon.name());
            let previous = appearance::foreground_window();
            ctx.show_viewport_immediate(
                ViewportId::from_hash_of(("cleandock-display-id", &identity)),
                viewport_builder(&title, location, scale),
                |child, class| {
                    if class == ViewportClass::Embedded {
                        return;
                    }
                    if child.input(|i| i.viewport().close_requested()) {
                        child.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(child, |ui| {
                            let r = child.screen_rect().shrink(1.0);
                            let painter = ui.painter();
                            painter.rect_filled(r, 18.0, Color32::from_rgb(26, 30, 40));
                            painter.rect_stroke(
                                r,
                                18.0,
                                Stroke::new(1.0_f32, Color32::from_rgb(83, 130, 207)),
                            );
                            painter.text(
                                r.center() - vec2(0.0, 13.0),
                                Align2::CENTER_CENTER,
                                (index + 1).to_string(),
                                FontId::proportional(58.0),
                                Color32::WHITE,
                            );
                            painter.text(
                                r.center() + vec2(0.0, 44.0),
                                Align2::CENTER_CENTER,
                                format!(
                                    "{} × {}",
                                    mon.full.right - mon.full.left,
                                    mon.full.bottom - mon.full.top
                                ),
                                FontId::proportional(14.0),
                                Color32::from_gray(205),
                            );
                        });
                },
            );
            if let Some(hwnd) = appearance::owned_viewport(&title) {
                appearance::style_window(hwnd);
                appearance::place_if_changed(hwnd, location);
                if let Some(previous) = previous {
                    appearance::restore_foreground(hwnd, previous);
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn draw_secondary_dock(
        &mut self,
        ctx: &Context,
        mon: Mon,
        slot: usize,
        state: &mut SecondaryDock,
        foreground: Option<(RECT, bool)>,
    ) {
        let profile = self.settings.extra_placement(&mon.identity(), slot);
        let edge = profile.edge;
        let vertical = edge.vertical();
        let scale = mon.scale();
        let work = mon.work;
        let screen = local_rect(work, scale);
        if screen.width() < 100.0 || screen.height() < 100.0 {
            state.preview.dismiss();
            state.acrylic.hide();
            return;
        }
        let filter = self
            .settings
            .per_display_windows
            .then_some(mon.handle.0 as isize);
        // Unchanged snapshots and settings reuse the same per-display model.
        if state.generation != Some(self.dock_model_generation) || state.filter != filter {
            let desired = self.desired(&mut state.order, filter, false);
            state.items = desired
                .into_iter()
                .map(|d| {
                    let mut item = AnimItem::new(&d.key);
                    item.apply(d);
                    item.presence = Spring::at(1.0);
                    item
                })
                .collect();
            state.generation = Some(self.dock_model_generation);
            state.filter = filter;
        }
        let items = &state.items;
        let icon = self.settings.icon_size.clamp(
            *crate::settings::ICON_SIZE.start(),
            *crate::settings::ICON_SIZE.end(),
        );
        let step = icon + self.settings.icon_spacing.max(4.0);
        let depth = self.settings.dock_size.max(icon + 14.0);
        let axis = if vertical {
            screen.height()
        } else {
            screen.width()
        };
        let fixed = if self.settings.dedicated_tray {
            3.0
        } else {
            2.0
        };
        let clock_width = if self.settings.show_clock && !vertical {
            76.0
        } else if self.settings.show_clock {
            step
        } else {
            0.0
        };
        let capacity = (((axis - 24.0 - fixed * step - clock_width) / step)
            .floor()
            .max(0.0)) as usize;
        let capacity = capacity.min(60);
        state.offset = state.offset.min(items.len().saturating_sub(capacity));
        let target_count = capacity.min(items.len());
        let target_length =
            (fixed * step + target_count as f32 * step + clock_width + 16.0).min(axis - 12.0);
        let animate_length = self.settings.smooth_dock_resize
            && self.settings.animations
            && !state.visibility.hidden
            && !self.gaming_active
            && !self.settings.low_resource_mode
            && !self.settings.reduced_motion
            && !(self.settings.battery_saver_mode && self.power.battery_saver);
        if animate_length && state.length.v > 0.0 {
            let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
            let speed = self.settings.animation_speed * self.settings.animation_profile.speed();
            if state
                .length
                .step(target_length, dt, 130.0 * speed * speed, 1.0)
            {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        } else {
            state.length = Spring::at(target_length);
        }
        let minimum = (fixed * step + clock_width + 16.0).min(target_length);
        let length = state.length.v.clamp(minimum, axis - 12.0);
        // Do not expose controls outside the animated visible footprint.
        let count = (((length + 0.5 - fixed * step - clock_width - 16.0) / step)
            .floor()
            .max(0.0) as usize)
            .min(target_count);
        let (x, y) = edge.anchor(profile.alignment);
        let layout = crate::geometry::dock_rect(
            screen,
            if vertical {
                vec2(depth, length)
            } else {
                vec2(length, depth)
            },
            x,
            y,
        );
        let place = physical_rect(layout, work, scale);

        let cursor = appearance::cursor_position().map(|(x, y)| {
            pos2(
                (x - work.left) as f32 / scale,
                (y - work.top) as f32 / scale,
            )
        });
        let fg = foreground;
        let overlap = fg.is_some_and(|(r, _)| {
            r.left < place.right
                && r.right > place.left
                && r.top < place.bottom
                && r.bottom > place.top
        });
        let fullscreen = fg.is_some_and(|(r, zoomed)| {
            !zoomed
                && (r.left - mon.full.left).abs() <= 3
                && (r.right - mon.full.right).abs() <= 3
                && (r.top - mon.full.top).abs() <= 3
                && (r.bottom - mon.full.bottom).abs() <= 3
        });
        let name = mon.identity();
        let local_panel = self
            .secondary_panel
            .as_ref()
            .is_some_and(|p| p.device == name);
        let on_display = appearance::cursor_position().is_some_and(|(x, y)| {
            x >= mon.full.left && x < mon.full.right && y >= mon.full.top && y < mon.full.bottom
        });
        let cursor_elsewhere = self.settings.cursor_display_only && !on_display;
        state.visibility.update(
            VisibilityInput {
                overlap: self.settings.intelligent_hide && overlap,
                fullscreen: (self.settings.fullscreen_hide && fullscreen) || cursor_elsewhere,
                at_edge: cursor.is_some_and(|p| {
                    crate::dock_features::reveal_edge(
                        screen,
                        layout,
                        edge,
                        p,
                        self.settings.reveal_sensitivity,
                    )
                }),
                inside: cursor.is_some_and(|p| layout.expand(8.0).contains(p)),
                hold_open: local_panel || state.preview.is_open(),
                reveal_delay: Duration::from_millis(self.settings.reveal_delay_ms.into()),
                hide_delay: Duration::from_millis(self.settings.hide_delay_ms.into()),
            },
            Instant::now(),
        );
        if state.visibility.hidden {
            state.length = Spring::at(target_length);
            state.acrylic.hide();
            state.preview.dismiss();
        }

        // Only visible app artwork is requested; the existing worker/cache is
        // shared with the primary dock rather than spawned for each monitor.
        for item in items
            .iter()
            .skip(state.offset)
            .take(count)
            .filter(|_| !state.visibility.hidden)
        {
            if !matches!(item.kind, ItemKind::TaskView | ItemKind::Recycle) {
                self.request_icon(item.path.clone());
                if let Some(path) = self.settings.custom_icon(&item.path).map(|p| p.to_owned()) {
                    self.request_icon(path);
                }
            }
        }

        let title = format!("CleanDock display {}", name);
        let id = ViewportId::from_hash_of(("cleandock-monitor", &name));
        let mut intents = Vec::new();
        let mut targets = Vec::new();
        let mut scroll = 0.0;
        let light = self.light;
        let visible = !state.visibility.hidden;
        let current_offset = state.offset;
        let previous_foreground = if state.hwnd.0.is_null() {
            appearance::foreground_window()
        } else {
            None
        };
        ctx.show_viewport_immediate(
            id,
            viewport_builder(&title, place, scale).with_visible(visible),
            |child, class| {
                if class == ViewportClass::Embedded || !visible {
                    return;
                }
                if child.input(|i| i.viewport().close_requested()) {
                    // Closing a secondary window must not exit or disable the root.
                    child.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(child, |ui| {
                        let r = child.screen_rect();
                        let painter = ui.painter();
                        let alpha = (self.settings.opacity as f32
                            * 2.55
                            * if state.acrylic.active() {
                                1.0 - f32::from(self.settings.glass_transparency) * 0.008
                            } else {
                                1.0
                            })
                        .round() as u8;
                        let fill = if self.settings.custom_tint {
                            let [r, g, b] = self.settings.tint;
                            Color32::from_rgba_unmultiplied(r, g, b, alpha)
                        } else if light {
                            Color32::from_rgba_unmultiplied(245, 248, 252, alpha)
                        } else {
                            Color32::from_rgba_unmultiplied(26, 30, 38, alpha)
                        };
                        let fg = if light {
                            Color32::from_gray(30)
                        } else {
                            Color32::from_gray(235)
                        };
                        let radius = crate::geometry::dock_corner_radius(
                            r,
                            self.settings.effective_roundness(),
                        );
                        painter.rect_filled(r, radius, fill);
                        painter.rect_stroke(
                            r.shrink(0.5),
                            radius,
                            Stroke::new(1.0_f32, fg.gamma_multiply(0.2)),
                        );
                        let slot_rect = |n: usize| {
                            let t = 8.0 + step * (n as f32 + 0.5);
                            Rect::from_center_size(
                                if vertical {
                                    pos2(r.center().x, r.top() + t)
                                } else {
                                    pos2(r.left() + t, r.center().y)
                                },
                                Vec2::splat(icon),
                            )
                        };
                        let launch = slot_rect(0);
                        let response = hit_button(
                            ui,
                            launch,
                            Id::new(("secondary-start", &name)),
                            "Launcher",
                            fg,
                        );
                        if let Some(logo) = &self.start_logo {
                            painter.image(
                                logo.id(),
                                launch.shrink(icon * 0.18),
                                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            painter.text(
                                launch.center(),
                                Align2::CENTER_CENTER,
                                "⌕",
                                FontId::proportional(icon * 0.6),
                                fg,
                            );
                        }
                        if response.clicked() {
                            intents.push(DockIntent::Panel(Page::Launcher));
                        }

                        let settings = slot_rect(1);
                        let response = hit_button(
                            ui,
                            settings,
                            Id::new(("secondary-settings", &name)),
                            "CleanDock Settings",
                            fg,
                        );
                        controls::settings_app_icon(
                            painter,
                            settings.shrink(2.0),
                            light,
                            self.settings.icon_shape,
                        );
                        if response.clicked() {
                            intents.push(DockIntent::Settings);
                        }

                        let mut hit_items = Vec::new();
                        for (n, (index, item)) in items
                            .iter()
                            .enumerate()
                            .skip(current_offset)
                            .take(count)
                            .enumerate()
                        {
                            let rect = slot_rect(2 + n);
                            if !r.contains_rect(rect) {
                                continue;
                            }
                            if self.settings.show_separators
                                && n > 0
                                && (self
                                    .settings
                                    .app_rule(&item.path)
                                    .is_some_and(|a| a.separator_before)
                                    || items[index - 1].kind != item.kind
                                    || items[index - 1].pinned != item.pinned)
                            {
                                let c = if vertical {
                                    pos2(
                                        r.center().x,
                                        rect.top() - self.settings.icon_spacing / 2.0,
                                    )
                                } else {
                                    pos2(
                                        rect.left() - self.settings.icon_spacing / 2.0,
                                        r.center().y,
                                    )
                                };
                                let d = if vertical {
                                    vec2(depth * 0.25, 0.0)
                                } else {
                                    vec2(0.0, depth * 0.25)
                                };
                                painter.line_segment(
                                    [c - d, c + d],
                                    Stroke::new(1.0_f32, fg.gamma_multiply(0.35)),
                                );
                            }
                            let label = if item.windows.len() > 1 {
                                format!("{} · {} windows", item.name, item.windows.len())
                            } else {
                                item.name.clone()
                            };
                            let response = hit_button(
                                ui,
                                rect,
                                Id::new(("secondary-app", &name, &item.key)),
                                &label,
                                fg,
                            );
                            let hover = child.input(|i| i.pointer.hover_pos());
                            let zoom = if self.magnification() > 1.0
                                && hover.is_some_and(|p| r.contains(p))
                            {
                                let p = hover.unwrap_or(rect.center());
                                let distance = if vertical {
                                    (p.y - rect.center().y).abs()
                                } else {
                                    (p.x - rect.center().x).abs()
                                };
                                crate::dock_features::magnification(
                                    distance,
                                    icon * self.settings.magnification_radius,
                                    self.magnification() - 1.0,
                                )
                                .min((step - 1.0) / icon)
                                .min((depth - 8.0) / icon)
                                .max(1.0)
                            } else {
                                1.0
                            };
                            let art = Rect::from_center_size(
                                rect.center(),
                                rect.shrink(2.0).size() * zoom,
                            );
                            self.paint_icon(painter, item, art, 1.0, fg);
                            if !item.windows.is_empty()
                                && self.settings.indicator_style
                                    != crate::settings::IndicatorStyle::None
                            {
                                let c = match edge {
                                    DockEdge::Bottom => pos2(rect.center().x, r.bottom() - 3.5),
                                    DockEdge::Top => pos2(rect.center().x, r.top() + 3.5),
                                    DockEdge::Left => pos2(r.left() + 3.5, rect.center().y),
                                    DockEdge::Right => pos2(r.right() - 3.5, rect.center().y),
                                };
                                let color = self.indicator_color(Color32::from_rgb(119, 184, 255));
                                let active = self.settings.focus_indicator
                                    && item
                                        .windows
                                        .iter()
                                        .any(|w| w.hwnd == self.snapshot.foreground);
                                let indicator =
                                    color.gamma_multiply(if active { 1.0 } else { 0.65 });
                                match self.settings.indicator_style {
                                    crate::settings::IndicatorStyle::Bars
                                    | crate::settings::IndicatorStyle::Automatic
                                        if active || item.windows.len() > 1 =>
                                    {
                                        painter.rect_filled(
                                            Rect::from_center_size(
                                                c,
                                                if vertical {
                                                    vec2(3.0, 13.0)
                                                } else {
                                                    vec2(13.0, 3.0)
                                                },
                                            ),
                                            1.5,
                                            indicator,
                                        );
                                    }
                                    crate::settings::IndicatorStyle::Glow => {
                                        painter.circle_filled(
                                            c,
                                            4.0,
                                            indicator.gamma_multiply(0.3),
                                        );
                                        painter.circle_filled(c, 2.0, indicator);
                                    }
                                    _ => {
                                        painter.circle_filled(c, 2.0, indicator);
                                    }
                                }
                            }
                            if let Some(label) =
                                crate::dock_features::window_group_label(item.windows.len())
                            {
                                let badge = Rect::from_min_size(
                                    rect.min,
                                    vec2(15.0 + label.len().saturating_sub(1) as f32 * 4.0, 15.0),
                                );
                                painter.rect_filled(badge, 7.5, Color32::from_rgb(38, 80, 138));
                                painter.text(
                                    badge.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(10.0),
                                    Color32::WHITE,
                                );
                            }
                            if self.settings.show_notification_badges && !self.quiet_now() {
                                if let Some(b) = self
                                    .frame_badges
                                    .get(&item.key)
                                    .filter(|b| b.count > 0 || b.attention)
                                {
                                    let c = rect.right_top() + vec2(-5.0, 5.0);
                                    painter.circle_filled(c, 8.0, Color32::from_rgb(198, 57, 65));
                                    painter.text(
                                        c,
                                        Align2::CENTER_CENTER,
                                        if b.count > 99 {
                                            "99+".into()
                                        } else if b.count > 0 {
                                            b.count.to_string()
                                        } else {
                                            "!".into()
                                        },
                                        FontId::proportional(9.0),
                                        Color32::WHITE,
                                    );
                                }
                            }
                            if response.double_clicked() && self.settings.double_click_minimize {
                                intents.extend(
                                    item.windows.iter().map(|w| DockIntent::Minimize(w.hwnd)),
                                );
                            } else if response.clicked() {
                                intents.push(DockIntent::Click(index));
                            }
                            if response.middle_clicked() {
                                intents.push(DockIntent::Launch(index));
                            }
                            if response.secondary_clicked() {
                                // Native menu can extend beyond the compact dock viewport.
                                intents.push(DockIntent::Context(index));
                            }
                            hit_items.push((index, rect));
                            if !item.windows.is_empty() {
                                targets.push((index, physical_rect(rect, place, scale)));
                            }
                        }
                        if self.settings.dedicated_tray {
                            let rect = slot_rect(2 + count);
                            if hit_button(
                                ui,
                                rect,
                                Id::new(("secondary-tray", &name)),
                                "System tray",
                                fg,
                            )
                            .clicked()
                            {
                                intents.push(DockIntent::Panel(Page::Tray));
                            }
                            painter.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                "⌃",
                                FontId::proportional(22.0),
                                fg,
                            );
                        }
                        if self.settings.show_clock {
                            let now = unsafe {
                                windows::Win32::System::SystemInformation::GetLocalTime()
                            };
                            let c = if vertical {
                                pos2(r.center().x, r.bottom() - step / 2.0 - 6.0)
                            } else {
                                pos2(r.right() - clock_width / 2.0 - 6.0, r.center().y)
                            };
                            let hit = Rect::from_center_size(
                                c,
                                if vertical {
                                    vec2(depth - 6.0, step - 4.0)
                                } else {
                                    vec2(clock_width - 4.0, depth - 8.0)
                                },
                            );
                            if hit_button(
                                ui,
                                hit,
                                Id::new(("secondary-clock", &name)),
                                "Control Center",
                                fg,
                            )
                            .clicked()
                            {
                                intents.push(DockIntent::Panel(Page::Quick));
                            }
                            painter.text(
                                c,
                                Align2::CENTER_CENTER,
                                format_clock(now.wHour, now.wMinute, self.settings.clock_24h),
                                FontId::proportional(if vertical { 10.5 } else { 12.0 }),
                                fg,
                            );
                        }
                        scroll = child.input(|i| i.raw_scroll_delta.y);
                        let dropped = child.input(|i| i.raw.dropped_files.clone());
                        if !dropped.is_empty() {
                            let pointer = child.input(|i| i.pointer.hover_pos()).or_else(|| {
                                appearance::cursor_position().map(|(x, y)| {
                                    pos2(
                                        (x - place.left) as f32 / scale,
                                        (y - place.top) as f32 / scale,
                                    )
                                })
                            });
                            let on = pointer.and_then(|p| {
                                hit_items
                                    .iter()
                                    .find(|(_, r)| r.contains(p))
                                    .map(|(n, _)| *n)
                            });
                            if !pointer.is_some_and(|p| r.contains(p)) {
                                return;
                            }
                            intents.extend(
                                dropped
                                    .into_iter()
                                    .filter_map(|f| f.path)
                                    .map(|p| DockIntent::Drop(on, p)),
                            );
                        }
                    });
            },
        );
        if !visible {
            return;
        }
        // eframe supplies the viewport; Win32 corrects the initial logical
        // placement in physical virtual-screen space (negative origins and DPI).
        if let Some(hwnd) = appearance::owned_viewport(&title) {
            let radius = crate::geometry::dock_corner_radius(
                local_rect(place, scale),
                self.settings.effective_roundness(),
            );
            let diameter = (radius * scale * 2.0).round() as i32;
            if state.hwnd != hwnd
                || state.last_rect != Some(place)
                || state.last_diameter != Some(diameter)
            {
                state.acrylic.hide();
                if state.hwnd != hwnd {
                    appearance::style_window(hwnd);
                    if let Some(previous) = previous_foreground {
                        appearance::restore_foreground(hwnd, previous);
                    }
                }
                if appearance::place(
                    hwnd,
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                ) {
                    let w = place.right - place.left;
                    let h = place.bottom - place.top;
                    appearance::set_hit_regions(
                        hwnd,
                        &[crate::geometry::HitRegion {
                            bounds: (0, 0, w, h),
                            diameter,
                        }],
                    );
                    state.last_rect = Some(place);
                    state.last_diameter = Some(diameter);
                }
                state.hwnd = hwnd;
            } else {
                appearance::place_if_changed(hwnd, place);
            }
            let was_glass = state.acrylic.active();
            if self.settings.effective_glass()
                && self.settings.dock_glass_blur
                && !self.settings.low_resource_mode
                && !self.gaming_active
                && !local_panel
                && state.last_rect == Some(place)
            {
                state.acrylic.show(
                    hwnd,
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                    diameter,
                    light,
                );
            } else {
                state.acrylic.hide();
            }
            if was_glass != state.acrylic.active() {
                ctx.request_repaint();
            }
        } else {
            state.acrylic.hide();
            state.hwnd = HWND::default();
            state.last_rect = None;
            state.last_diameter = None;
        }

        if scroll < 0.0 {
            state.offset = state
                .offset
                .saturating_add(1)
                .min(items.len().saturating_sub(capacity));
        }
        if scroll > 0.0 {
            state.offset = state.offset.saturating_sub(1);
        }
        let target_window = |hwnd| {
            items
                .iter()
                .flat_map(|item| item.windows.iter())
                .find(|w| w.hwnd == hwnd)
        };
        for intent in intents {
            match intent {
                DockIntent::Settings => {
                    self.secondary_panel = None;
                    self.open_panel(true);
                }
                DockIntent::Panel(page) => {
                    if self
                        .secondary_panel
                        .as_ref()
                        .is_some_and(|p| p.device == name && p.page == page)
                    {
                        self.secondary_panel = None;
                    } else {
                        self.close_panel();
                        state.preview.dismiss();
                        self.start_secondary_panel(name.clone(), page, place, edge);
                    }
                }
                DockIntent::Click(index) => {
                    let item = &items[index];
                    match item.windows.as_slice() {
                        [] => self.launch_secondary_item(item, ctx),
                        [window]
                            if self.snapshot.foreground == window.hwnd && !window.minimized =>
                        {
                            shell::minimize_window(window)
                        }
                        [window] => shell::activate_window(window),
                        windows if self.settings.application_overview => {
                            if self.settings.live_previews
                                && !self.settings.low_resource_mode
                                && !self.gaming_active
                            {
                                state.preview.request(&item.key);
                            } else if !state.hwnd.0.is_null() {
                                let choices: Vec<_> = windows
                                    .iter()
                                    .map(|w| (w.title.clone(), w.clone()))
                                    .collect();
                                if let Some(window) = menu::popup(state.hwnd, &choices) {
                                    shell::activate_window(&window);
                                }
                            }
                        }
                        windows => shell::activate_window(&windows[0]),
                    }
                }
                DockIntent::Context(index) => {
                    let item = &items[index];
                    let mut choices = vec![("Open".to_owned(), DockIntent::Launch(index))];
                    if matches!(
                        item.kind,
                        ItemKind::App | ItemKind::Recent | ItemKind::Folder
                    ) {
                        choices.push((
                            (if item.pinned { "Unpin" } else { "Pin to dock" }).into(),
                            if item.pinned {
                                DockIntent::Unpin(index)
                            } else {
                                DockIntent::Pin(index)
                            },
                        ));
                    }
                    if self.settings.recent_jump_lists
                        && matches!(item.kind, ItemKind::App | ItemKind::Recent)
                    {
                        choices.push(("Recent documents…".into(), DockIntent::Recent(index)));
                    }
                    if self.settings.desktop_reveal_action {
                        choices.push(("Show desktop".into(), DockIntent::ShowDesktop));
                    }
                    for window in item.windows.iter().take(16) {
                        let title: String = window.title.chars().take(70).collect();
                        choices.push((
                            format!("Switch to {title}"),
                            DockIntent::Activate(window.hwnd),
                        ));
                        choices.push((
                            format!("Minimize {title}"),
                            DockIntent::Minimize(window.hwnd),
                        ));
                        choices.push((format!("Close {title}"), DockIntent::Close(window.hwnd)));
                    }
                    if !state.hwnd.0.is_null() {
                        match menu::popup(state.hwnd, &choices) {
                            Some(DockIntent::Launch(_)) => self.launch_secondary_item(item, ctx),
                            Some(DockIntent::Recent(_)) => self.open_app_recent(
                                item.name.clone(),
                                item.path.clone(),
                                item.windows.first().cloned(),
                            ),
                            Some(DockIntent::ShowDesktop) => {
                                self.control(Control::Shortcut(&[0x5b, 0x44]), ctx)
                            }
                            Some(DockIntent::Pin(_)) => {
                                self.pin(item.name.clone(), item.path.clone(), item.args.clone())
                            }
                            Some(DockIntent::Unpin(_)) => {
                                self.control(Control::UnpinApp(item.path.clone()), ctx)
                            }
                            Some(DockIntent::Activate(hwnd)) => {
                                if let Some(window) = target_window(hwnd) {
                                    shell::activate_window(window);
                                }
                            }
                            Some(DockIntent::Minimize(hwnd)) => {
                                if let Some(window) = target_window(hwnd) {
                                    shell::minimize_window(window);
                                }
                            }
                            Some(DockIntent::Close(hwnd)) => {
                                if let Some(window) = target_window(hwnd) {
                                    shell::close_window(window);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                DockIntent::Recent(index) => {
                    let item = &items[index];
                    self.open_app_recent(
                        item.name.clone(),
                        item.path.clone(),
                        item.windows.first().cloned(),
                    );
                }
                DockIntent::ShowDesktop => self.control(Control::Shortcut(&[0x5b, 0x44]), ctx),
                DockIntent::Launch(index) => self.launch_secondary_item(&items[index], ctx),
                DockIntent::Pin(index) => {
                    let item = &items[index];
                    self.pin(item.name.clone(), item.path.clone(), item.args.clone());
                }
                DockIntent::Unpin(index) => {
                    self.control(Control::UnpinApp(items[index].path.clone()), ctx)
                }
                DockIntent::Activate(hwnd) => {
                    if let Some(window) = target_window(hwnd) {
                        shell::activate_window(window);
                    }
                }
                DockIntent::Minimize(hwnd) => {
                    if let Some(window) = target_window(hwnd) {
                        shell::minimize_window(window);
                    }
                }
                DockIntent::Close(hwnd) => {
                    if let Some(window) = target_window(hwnd) {
                        shell::close_window(window);
                    }
                }
                DockIntent::Drop(Some(index), path) => {
                    let item = &items[index];
                    self.open_dropped_file(&item.path, &item.args, item.kind, path);
                }
                DockIntent::Drop(None, path) => self.pin_dropped(path),
            }
        }
        if !state.hwnd.0.is_null()
            && self.settings.live_previews
            && !self.settings.low_resource_mode
            && !self.gaming_active
            && self.secondary_panel.is_none()
            && !self.quick_open
        {
            let native_targets: Vec<_> = targets
                .iter()
                .map(|(index, icon)| {
                    let anchor = if vertical {
                        RECT {
                            left: place.left,
                            right: place.right,
                            ..*icon
                        }
                    } else {
                        RECT {
                            top: place.top,
                            bottom: place.bottom,
                            ..*icon
                        }
                    };
                    preview::Target {
                        key: &items[*index].key,
                        windows: &items[*index].windows,
                        icon: *icon,
                        anchor,
                        edge,
                    }
                })
                .collect();
            if state.preview.update(
                state.hwnd,
                &native_targets,
                mon.work,
                scale,
                light,
                self.settings.preview_delay_ms,
            ) {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        } else {
            state.preview.dismiss();
        }
    }

    fn launch_secondary_item(&mut self, item: &AnimItem, ctx: &Context) {
        match item.kind {
            ItemKind::TaskView => self.control(Control::Shortcut(&[0x5b, 0x09]), ctx),
            ItemKind::Folder if self.settings.folder_stacks => self.open_stack(item.path.clone()),
            _ => self.control(
                Control::Launch {
                    target: item.path.clone(),
                    args: item.args.clone(),
                },
                ctx,
            ),
        }
    }

    fn start_secondary_panel(&mut self, device: String, page: Page, anchor: RECT, edge: DockEdge) {
        let mut input = PanelInput::default();
        if page == Page::Launcher {
            input.autofocus = true;
            input.search_kind =
                controls::SearchKind::from_preference(self.settings.launcher_default_filter);
            self.file_search_id = self.file_search_id.wrapping_add(1);
            self.file_search = FileSearchResult::default();
            self.refresh_launcher();
            if self.settings.recent_documents {
                let _ = self.extras_tx.send(platform::dock_extras::Command::Recent);
            }
        } else {
            self.refresh_controls();
        }
        self.secondary_panel = Some(SecondaryPanel {
            device,
            page,
            input,
            anchor,
            edge,
            focus: true,
            opened: Instant::now(),
        });
    }

    fn draw_secondary_panel(&mut self, ctx: &Context) {
        let Some(mut panel) = self.secondary_panel.take() else {
            return;
        };
        let Some(mon) = self
            .monitors
            .iter()
            .find(|m| m.identity() == panel.device)
            .copied()
        else {
            return;
        };
        let scale = mon.scale();
        if let Some(current) = self
            .secondary_docks
            .get(&panel.device)
            .and_then(|state| state.last_rect)
        {
            panel.anchor = current;
        }
        if let Some(slot) = selected_monitors(
            &self.monitors,
            self.settings.monitor,
            self.settings.dock_display_count,
        )
        .iter()
        .position(|m| m.identity() == panel.device)
        {
            panel.edge = self.settings.extra_placement(&panel.device, slot).edge;
        }
        let work = mon.work;
        let screen = local_rect(work, scale);
        let anchor = Rect::from_min_max(
            pos2(
                (panel.anchor.left - work.left) as f32 / scale,
                (panel.anchor.top - work.top) as f32 / scale,
            ),
            pos2(
                (panel.anchor.right - work.left) as f32 / scale,
                (panel.anchor.bottom - work.top) as f32 / scale,
            ),
        );
        let (w, h) = match panel.page {
            Page::Launcher => (controls::LAUNCHER_WIDTH, controls::LAUNCHER_HEIGHT),
            Page::Quick => (
                controls::QUICK_WIDTH,
                controls::QUICK_HEIGHT + controls::QUICK_MEDIA_HEIGHT,
            ),
            Page::Notifications => (
                controls::WIDTH,
                controls::notification_height(
                    self.frame_badges.len(),
                    controls::notification_group_count(&self.badge_history),
                    self.settings.update_notifications
                        && !self.safe_mode
                        && controls::update_notification_visible(Some(&self.update)),
                    controls::has_conflict_warning(),
                    self.settings.do_not_disturb,
                ),
            ),
            _ => (controls::WIDTH, controls::DETAIL_HEIGHT),
        };
        let layout = if panel.edge.vertical() {
            crate::geometry::side_popup(screen, anchor, panel.edge == DockEdge::Left, w, h)
        } else {
            crate::geometry::dock_popup(screen, anchor, None, w, h)
        };
        let place = physical_rect(layout, work, scale);
        let title = format!("CleanDock panel {}", panel.device);
        let mut close = false;
        let mut commands = Vec::new();
        let focus = std::mem::take(&mut panel.focus);
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of(("cleandock-secondary-panel", &panel.device)),
            viewport_builder(&title, place, scale),
            |child, class| {
                if class == ViewportClass::Embedded
                    || child.input(|i| {
                        i.viewport().close_requested()
                            || (i.key_pressed(Key::Escape) && !panel.input.power_menu_open)
                    })
                {
                    close = true;
                    return;
                }
                if focus {
                    child.send_viewport_cmd(ViewportCommand::Focus);
                }
                if !focus
                    && panel.opened.elapsed() > Duration::from_millis(350)
                    && child.input(|i| i.viewport().focused == Some(false))
                {
                    // A click on another window dismisses this transient flyout.
                    // A power popover inside it retains focus on the same viewport.
                    close = true;
                    return;
                }
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(child, |ui| {
                        let rect = child.screen_rect();
                        let state = controls::State {
                            power: &self.power,
                            audio: &self.audio,
                            net: &self.net,
                            radios: &self.radios,
                            native_switches: self.native_switches,
                            brightness: self.brightness,
                            health: self.battery_health,
                            notice: self.notice.as_ref().map(|(s, _)| s.as_str()),
                            light: self.light,
                        };
                        match panel.page {
                            Page::Launcher => controls::launcher(
                                ui,
                                rect,
                                self.light,
                                &self.launcher_apps,
                                &self.file_search,
                                &self.recent_documents,
                                &self.settings,
                                &self.icons,
                                &mut panel.input,
                                self.launcher_loading,
                                self.notice.as_ref().map(|(s, _)| s.as_str()),
                                &mut commands,
                            ),
                            Page::Notifications => {
                                let rows: Vec<_> = self
                                    .notification_model
                                    .iter()
                                    .filter_map(|item| {
                                        self.frame_badges.get(&item.key).map(|badge| {
                                            (item.key.clone(), item.name.clone(), *badge)
                                        })
                                    })
                                    .collect();
                                controls::notification_panel(
                                    ui,
                                    rect,
                                    self.light,
                                    &rows,
                                    &self.icons,
                                    &self.badge_history,
                                    self.settings.do_not_disturb,
                                    false,
                                    self.animation_enabled(),
                                    (self.settings.update_notifications && !self.safe_mode)
                                        .then_some(&self.update),
                                    &mut commands,
                                );
                            }
                            Page::Tray => controls::tray_panel(
                                ui,
                                rect,
                                self.light,
                                &self.settings,
                                &self.icons,
                                &state,
                                &mut commands,
                            ),
                            Page::Quick => {
                                if let Some(action) = controls::quick_with_media(
                                    ui,
                                    rect,
                                    state,
                                    false,
                                    true,
                                    self.media.as_ref(),
                                    self.media_artwork.as_ref(),
                                    &mut commands,
                                ) {
                                    if let Some(media) = self.media.as_ref() {
                                        let _ = self.media_tx.send(platform::media::Command {
                                            source_id: media.source_id.clone(),
                                            action,
                                        });
                                    }
                                }
                            }
                            Page::Wifi => controls::wifi_panel(
                                ui,
                                rect,
                                self.light,
                                &self.radios,
                                &self.wifi_list,
                                &mut panel.input,
                                &mut commands,
                            ),
                            Page::Bluetooth => controls::bluetooth_panel(
                                ui,
                                rect,
                                self.light,
                                &self.radios,
                                &self.bluetooth_list,
                                &mut panel.input,
                                &mut commands,
                            ),
                            Page::Sound | Page::Display | Page::Accessibility => {
                                controls::extra_panel(
                                    ui,
                                    rect,
                                    self.light,
                                    panel.page,
                                    state,
                                    &self.audio_outputs,
                                    &mut commands,
                                )
                            }
                            _ => {}
                        }
                    });
            },
        );
        if !close {
            if let Some(hwnd) = appearance::owned_viewport(&title) {
                appearance::place_if_changed(hwnd, place);
            }
            for command in commands {
                match command {
                    Control::View(page)
                        if matches!(
                            page,
                            Page::Launcher
                                | Page::Tray
                                | Page::Quick
                                | Page::Wifi
                                | Page::Bluetooth
                                | Page::Sound
                                | Page::Display
                                | Page::Accessibility
                                | Page::Notifications
                        ) =>
                    {
                        panel.page = page;
                        panel.input.clear_sensitive();
                        if page == Page::Wifi {
                            self.scan_wifi();
                        }
                        if page == Page::Bluetooth {
                            self.scan_bluetooth();
                        }
                        if page == Page::Launcher {
                            panel.input.search.clear();
                            panel.input.search_kind = controls::SearchKind::from_preference(
                                self.settings.launcher_default_filter,
                            );
                            panel.input.autofocus = true;
                            self.file_search_id = self.file_search_id.wrapping_add(1);
                            self.file_search = FileSearchResult::default();
                            if self.settings.recent_documents {
                                let _ = self.extras_tx.send(platform::dock_extras::Command::Recent);
                            }
                            self.refresh_launcher();
                        }
                    }
                    Control::View(page) => {
                        close = true;
                        self.open_page(page);
                    }
                    Control::DismissPanel => close = true,
                    Control::Settings
                    | Control::Launch { .. }
                    | Control::Uri(_)
                    | Control::PowerAction(_)
                    | Control::PowerMenu
                    | Control::Shortcut(_) => {
                        close = true;
                        self.control(command, ctx);
                    }
                    cmd => self.control(cmd, ctx),
                }
            }
        }
        if !close {
            self.secondary_panel = Some(panel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_selection_is_bounded_and_excludes_main() {
        assert_eq!(
            additional_indices(1, 0, 3).collect::<Vec<_>>(),
            Vec::<usize>::new()
        );
        assert_eq!(additional_indices(3, 1, 3).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(additional_indices(4, 0, 9).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(additional_indices(4, 2, 1).count(), 0);
    }

    #[test]
    fn placement_respects_negative_origin_and_dpi() {
        let base = RECT {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 880,
        };
        let physical = physical_rect(
            Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 60.0)),
            base,
            1.5,
        );
        assert_eq!(
            (physical.left, physical.top, physical.right, physical.bottom),
            (-1770, -125, -1170, -35)
        );
        assert_eq!(local_rect(physical, 1.5).size(), vec2(400.0, 60.0));
    }
}
