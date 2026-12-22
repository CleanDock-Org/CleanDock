//! Serializable, validated keyboard shortcuts. No Windows APIs or key capture.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutAction {
    Launcher,
    PlayPause,
    Next,
    Previous,
}

impl ShortcutAction {
    pub const ALL: [Self; 4] = [Self::Launcher, Self::PlayPause, Self::Next, Self::Previous];
    pub fn label(self) -> &'static str {
        match self {
            Self::Launcher => "Open / close launcher",
            Self::PlayPause => "Play / pause media",
            Self::Next => "Next track",
            Self::Previous => "Previous track",
        }
    }
}

// Win32 modifier flags, kept here so the preferences can be tested without Windows.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Modifier {
    Ctrl,
    CtrlShift,
    CtrlAlt,
    Alt,
    AltShift,
}
impl Modifier {
    pub const ALL: [Self; 5] = [
        Self::Ctrl,
        Self::CtrlShift,
        Self::CtrlAlt,
        Self::Alt,
        Self::AltShift,
    ];
    pub fn flags(self) -> u32 {
        match self {
            Self::Ctrl => 2,
            Self::CtrlShift => 2 | 4,
            Self::CtrlAlt => 2 | 1,
            Self::Alt => 1,
            Self::AltShift => 1 | 4,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::CtrlShift => "Ctrl + Shift",
            Self::CtrlAlt => "Ctrl + Alt",
            Self::Alt => "Alt",
            Self::AltShift => "Alt + Shift",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub modifier: Modifier,
    pub key: u8,
}
impl Shortcut {
    pub const fn ctrl(key: u8) -> Self {
        Self {
            modifier: Modifier::Ctrl,
            key,
        }
    }
    pub fn valid(self) -> bool {
        self.key == b' ' || self.key.is_ascii_uppercase() || self.key.is_ascii_digit()
    }
    pub fn key_label(key: u8) -> String {
        if key == b' ' {
            "Space".into()
        } else {
            char::from(key).to_string()
        }
    }
    pub fn label(self) -> String {
        format!("{} + {}", self.modifier.label(), Self::key_label(self.key))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Shortcuts {
    pub enabled: bool,
    // A key of zero is explicitly disabled. Unlike Option, this persists in TOML.
    pub launcher: Shortcut,
    pub play_pause: Shortcut,
    pub next: Shortcut,
    pub previous: Shortcut,
}
impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            // Opt-in: these are system-wide hotkeys.
            enabled: false,
            launcher: Shortcut {
                modifier: Modifier::CtrlAlt,
                key: b'K',
            },
            play_pause: Shortcut {
                modifier: Modifier::CtrlAlt,
                key: b' ',
            },
            next: Shortcut {
                modifier: Modifier::CtrlAlt,
                key: b'N',
            },
            previous: Shortcut {
                modifier: Modifier::CtrlAlt,
                key: b'S',
            },
        }
    }
}
impl Shortcuts {
    pub fn get(self, action: ShortcutAction) -> Option<Shortcut> {
        let binding = match action {
            ShortcutAction::Launcher => self.launcher,
            ShortcutAction::PlayPause => self.play_pause,
            ShortcutAction::Next => self.next,
            ShortcutAction::Previous => self.previous,
        };
        (binding.key != 0).then_some(binding)
    }
    pub fn set(&mut self, action: ShortcutAction, value: Option<Shortcut>) {
        let value = value.unwrap_or(Shortcut::ctrl(0));
        match action {
            ShortcutAction::Launcher => self.launcher = value,
            ShortcutAction::PlayPause => self.play_pause = value,
            ShortcutAction::Next => self.next = value,
            ShortcutAction::Previous => self.previous = value,
        }
    }
    pub fn conflicts(self, action: ShortcutAction, value: Shortcut) -> bool {
        ShortcutAction::ALL
            .into_iter()
            .any(|other| other != action && self.get(other) == Some(value))
    }
    /// Keep the first valid binding, disable only invalid/duplicate ones.
    pub fn validate(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for action in ShortcutAction::ALL {
            if self
                .get(action)
                .is_some_and(|key| !key.valid() || !seen.insert(key))
            {
                self.set(action, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_are_distinct_and_valid() {
        let mut bindings = Shortcuts::default();
        bindings.validate();
        assert_eq!(bindings, Shortcuts::default());
        assert_eq!(bindings.launcher.label(), "Ctrl + Alt + K");
        assert_eq!(bindings.play_pause.label(), "Ctrl + Alt + Space");
    }
    #[test]
    fn invalid_and_duplicate_bindings_are_disabled() {
        let mut bindings = Shortcuts::default();
        bindings.next = bindings.launcher;
        bindings.previous = Shortcut::ctrl(255);
        bindings.validate();
        assert!(
            bindings.get(ShortcutAction::Next).is_none()
                && bindings.get(ShortcutAction::Previous).is_none()
        );
        assert!(
            bindings.get(ShortcutAction::Launcher).is_some()
                && bindings.get(ShortcutAction::PlayPause).is_some()
        );
    }
}
