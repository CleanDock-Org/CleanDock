//! Keyboard Shortcuts settings subpage, shared by both settings layouts.
use super::{msg, resettable_detail_switch, settings_card, Icon, Palette};
use crate::shortcuts::{Modifier, Shortcut, ShortcutAction, Shortcuts};
use eframe::egui::{ComboBox, Id, RichText, Ui};

pub(super) fn show(ui: &mut Ui, p: Palette, shortcuts: &mut Shortcuts) {
    let defaults = Shortcuts::default();
    settings_card(ui, p, "Global shortcuts", |ui| {
        resettable_detail_switch(
            ui,
            p,
            &mut shortcuts.enabled,
            defaults.enabled,
            "Enable keyboard shortcuts",
            "Use DesktopUI shortcuts even while another app is focused.",
            Some(Icon::Sliders),
        );
        msg(ui, p, "These work even when another application is focused. Common combinations such as Ctrl + S may intercept that application's own shortcuts. Change or disable any binding below.");
    });
    settings_card(ui, p, "Launcher and media", |ui| {
        ui.add_enabled_ui(shortcuts.enabled, |ui| {
            for action in ShortcutAction::ALL {
                ui.push_id(action.label(), |ui| {
                    let original = shortcuts.get(action);
                    let mut candidate = original;
                    ui.label(
                        RichText::new(action.label())
                            .size(15.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if let Some(mut binding) = candidate {
                            ComboBox::from_id_salt("modifier")
                                .selected_text(binding.modifier.label())
                                .show_ui(ui, |ui| {
                                    for modifier in Modifier::ALL {
                                        ui.selectable_value(
                                            &mut binding.modifier,
                                            modifier,
                                            modifier.label(),
                                        );
                                    }
                                });
                            ComboBox::from_id_salt("key")
                                .selected_text(Shortcut::key_label(binding.key))
                                .show_ui(ui, |ui| {
                                    for key in
                                        std::iter::once(b' ').chain(b'A'..=b'Z').chain(b'0'..=b'9')
                                    {
                                        ui.selectable_value(
                                            &mut binding.key,
                                            key,
                                            Shortcut::key_label(key),
                                        );
                                    }
                                });
                            candidate = Some(binding);
                            if ui.button("Disable").clicked() {
                                candidate = None;
                            }
                        } else {
                            ui.label("Disabled");
                            if ui.button("Enable").clicked() {
                                candidate = defaults.get(action);
                            }
                        }
                        if ui.button("Reset").clicked() {
                            candidate = defaults.get(action);
                        }
                    });
                    let error = Id::new(("shortcut-conflict", action.label()));
                    if shortcuts.enabled && original.is_some() && candidate == original {
                        let status = crate::platform::win_key::shortcut_status(action);
                        ui.label(match status {
                            1 => "Registered with Windows",
                            2 => "Unavailable — Windows refused this shortcut",
                            _ => "Awaiting registration",
                        });
                    }
                    if candidate != original {
                        if candidate.is_some_and(|b| shortcuts.conflicts(action, b)) {
                            ui.ctx().data_mut(|d| d.insert_temp(error, true));
                        } else {
                            shortcuts.set(action, candidate);
                            ui.ctx().data_mut(|d| d.insert_temp(error, false));
                        }
                    }
                    if ui
                        .ctx()
                        .data_mut(|d| d.get_temp::<bool>(error).unwrap_or(false))
                    {
                        ui.label(
                            RichText::new(
                                "That combination is already assigned. Choose a different key.",
                            )
                            .color(p.danger),
                        );
                    }
                    ui.separator();
                });
            }
        });
        if ui.button("Reset all shortcuts").clicked() {
            let enabled = shortcuts.enabled;
            *shortcuts = defaults;
            shortcuts.enabled = enabled;
            for action in ShortcutAction::ALL {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::new(("shortcut-conflict", action.label())), false)
                });
            }
        }
        msg(ui, p, "The emergency taskbar restore shortcut is unchanged. If Windows refuses a registration, DesktopUI reports it instead of overriding another application's global shortcut.");
    });
}
