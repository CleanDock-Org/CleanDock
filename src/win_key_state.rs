//! Pure state machine for replacement-mode Windows-key taps and shortcuts.
//! A solo Windows press is never forwarded to the native Start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinKey {
    Left,
    Right,
}
impl WinKey {
    fn bit(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Down {
    Pass,
    Hold,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    Pass,
    Consume,
    Launch,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct TapState {
    pending: Option<WinKey>,
    pending_tap: bool,
    pending_injected: bool,
    forwarded: u8,
    blocked: u8,
}
impl TapState {
    /// A modifier already held before Win makes it a possible shortcut,
    /// but must not cause the native Start menu to receive a lone Win press.
    pub fn down(&mut self, key: WinKey, replacement: bool, modified: bool, injected: bool) -> Down {
        let bit = key.bit();
        if self.blocked & bit != 0 {
            return Down::Hold;
        }
        if self.forwarded & bit != 0 {
            return Down::Pass;
        }
        if let Some(p) = self.pending {
            // Repeat downs never toggle; pressing both Win keys is not a
            // real shortcut and must not replay a naked Windows key.
            if p != key {
                self.blocked |= bit;
            }
            return Down::Hold;
        }
        if replacement && self.forwarded == 0 {
            self.pending = Some(key);
            self.pending_tap = !modified;
            self.pending_injected = injected;
            Down::Hold
        } else {
            self.forwarded |= bit;
            Down::Pass
        }
    }

    /// Ignore incidental injected non-Win events during a physical tap.
    /// A deliberately injected Win chord (e.g. keyboard remapper) may replay
    /// its own injected chord key just like an ordinary physical chord.
    pub fn chord(&self, injected: bool) -> Option<WinKey> {
        self.pending.filter(|_| !injected || self.pending_injected)
    }

    /// Result of replaying a pending Windows-down before a different key.
    pub fn replayed(&mut self, accepted: bool) {
        if let Some(key) = self.pending.take() {
            if accepted {
                self.forwarded |= key.bit();
            } else {
                self.blocked |= key.bit();
            }
        }
    }

    /// A mode switch must finish consuming the release of any Win-down
    /// that we already swallowed, even after replacement has been disabled.
    pub fn cancel_pending(&mut self) {
        if let Some(key) = self.pending.take() {
            self.blocked |= key.bit();
        }
    }

    pub fn has_owned_input(&self) -> bool {
        self.pending.is_some() || self.blocked != 0
    }

    pub fn up(&mut self, key: WinKey, replacement: bool) -> Up {
        if self.pending == Some(key) {
            self.pending = None;
            return if replacement && self.pending_tap {
                Up::Launch
            } else {
                Up::Consume
            };
        }
        let bit = key.bit();
        if self.blocked & bit != 0 {
            self.blocked &= !bit;
            return Up::Consume;
        }
        if self.forwarded & bit != 0 {
            self.forwarded &= !bit;
            return Up::Pass;
        }
        // Unknown releases in replacement cannot trigger a native Start tap.
        // Win keys already held when the hook was installed are explicitly
        // marked forwarded and are released normally.
        if replacement {
            Up::Consume
        } else {
            Up::Pass
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_taps_never_reach_native_start() {
        for injected in [false, true] {
            let mut state = TapState::default();
            for key in [WinKey::Left, WinKey::Left, WinKey::Right, WinKey::Right] {
                assert_eq!(state.down(key, true, false, injected), Down::Hold);
                assert_eq!(state.up(key, true), Up::Launch);
                assert!(!state.has_owned_input());
            }
        }
    }

    #[test]
    fn floating_always_passes_windows_keys() {
        let mut state = TapState::default();
        for key in [WinKey::Left, WinKey::Right] {
            assert_eq!(state.down(key, false, false, false), Down::Pass);
            assert_eq!(state.up(key, false), Up::Pass);
        }
    }

    #[test]
    fn repeat_downs_and_duplicate_releases_do_not_toggle_twice() {
        let mut state = TapState::default();
        for _ in 0..20 {
            assert_eq!(state.down(WinKey::Left, true, false, false), Down::Hold);
        }
        assert_eq!(state.up(WinKey::Left, true), Up::Launch);
        assert_eq!(state.up(WinKey::Left, true), Up::Consume);
    }

    #[test]
    fn real_shortcut_releases_normally() {
        let mut state = TapState::default();
        state.down(WinKey::Left, true, false, false);
        assert_eq!(state.chord(false), Some(WinKey::Left));
        state.replayed(true);
        assert_eq!(state.up(WinKey::Left, true), Up::Pass);
    }

    #[test]
    fn incidental_injected_input_does_not_cancel_physical_tap() {
        let mut state = TapState::default();
        state.down(WinKey::Left, true, false, false);
        assert_eq!(state.chord(true), None);
        assert_eq!(state.up(WinKey::Left, true), Up::Launch);
    }

    #[test]
    fn injected_shortcut_is_supported_but_failed_replay_keeps_up_blocked() {
        let mut state = TapState::default();
        state.down(WinKey::Left, true, false, true);
        assert_eq!(state.chord(true), Some(WinKey::Left));
        state.replayed(false);
        assert_eq!(state.up(WinKey::Left, true), Up::Consume);
        assert_eq!(state.down(WinKey::Left, true, false, false), Down::Hold);
    }

    #[test]
    fn holding_both_win_keys_never_replays_naked_win() {
        let mut state = TapState::default();
        assert_eq!(state.down(WinKey::Left, true, false, false), Down::Hold);
        assert_eq!(state.down(WinKey::Right, true, false, false), Down::Hold);
        assert_eq!(state.up(WinKey::Left, true), Up::Launch);
        assert_eq!(state.up(WinKey::Right, true), Up::Consume);
        assert!(!state.has_owned_input());
    }

    #[test]
    fn modifier_first_shortcuts_work_without_naked_win_passthrough() {
        let mut state = TapState::default();
        assert_eq!(state.down(WinKey::Right, true, true, false), Down::Hold);
        assert_eq!(state.up(WinKey::Right, true), Up::Consume);
        state.down(WinKey::Right, true, true, false);
        assert_eq!(state.chord(false), Some(WinKey::Right));
        state.replayed(true);
        assert_eq!(state.up(WinKey::Right, true), Up::Pass);
    }

    #[test]
    fn switch_to_floating_finishes_owned_press_then_returns_to_native() {
        let mut state = TapState::default();
        state.down(WinKey::Left, true, false, false);
        state.cancel_pending();
        assert!(state.has_owned_input());
        assert_eq!(state.up(WinKey::Left, false), Up::Consume);
        assert!(!state.has_owned_input());
        assert_eq!(state.down(WinKey::Left, false, false, false), Down::Pass);
        assert_eq!(state.up(WinKey::Left, false), Up::Pass);
    }

    #[test]
    fn a_win_already_held_when_enabling_replacement_can_release_normally() {
        let mut state = TapState::default();
        state.down(WinKey::Left, false, false, false);
        assert_eq!(state.up(WinKey::Left, true), Up::Pass);
        assert_eq!(state.down(WinKey::Left, true, false, false), Down::Hold);
        assert_eq!(state.up(WinKey::Left, true), Up::Launch);
    }
}
