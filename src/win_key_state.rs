//! Pure classifier for a deferred Windows-key tap. The first Windows down
//! is held back; a real chord replays it, but a solo tap never enters Windows.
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
    Replay(WinKey),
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
    forwarded: u8,
    blocked: u8,
}
impl TapState {
    pub fn pending(&self) -> Option<WinKey> {
        self.pending
    }
    pub fn down(&mut self, key: WinKey, can_defer: bool) -> Down {
        let bit = key.bit();
        if self.blocked & bit != 0 {
            return Down::Hold;
        }
        if self.forwarded & bit != 0 {
            return Down::Pass;
        }
        if let Some(p) = self.pending {
            return if p == key {
                Down::Hold
            } else {
                Down::Replay(p)
            };
        }
        if can_defer && self.forwarded == 0 {
            self.pending = Some(key);
            Down::Hold
        } else {
            self.forwarded |= bit;
            Down::Pass
        }
    }
    /// Result of replaying a pending Windows-down before a different input.
    pub fn replayed(&mut self, accepted: bool) {
        if let Some(key) = self.pending.take() {
            if accepted {
                self.forwarded |= key.bit();
            } else {
                self.blocked |= key.bit();
            }
        }
    }
    pub fn up(&mut self, key: WinKey) -> Up {
        if self.pending == Some(key) {
            self.pending = None;
            return Up::Launch;
        }
        let bit = key.bit();
        if self.blocked & bit != 0 {
            self.blocked &= !bit;
            return Up::Consume;
        }
        self.forwarded &= !bit;
        Up::Pass
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_left_right_never_reach_windows() {
        for key in [WinKey::Left, WinKey::Right] {
            let mut s = TapState::default();
            assert_eq!(s.down(key, true), Down::Hold);
            assert_eq!(s.up(key), Up::Launch);
        }
    }
    #[test]
    fn two_standalone_taps_both_toggle_without_native_start() {
        let mut state = TapState::default();
        for key in [WinKey::Left, WinKey::Left, WinKey::Right, WinKey::Right] {
            assert_eq!(state.down(key, true), Down::Hold);
            assert_eq!(state.up(key), Up::Launch);
            assert!(state.pending().is_none());
        }
    }
    #[test]
    fn repeated_down_is_held_until_one_release() {
        let mut s = TapState::default();
        for _ in 0..20 {
            assert_eq!(s.down(WinKey::Left, true), Down::Hold);
        }
        assert_eq!(s.up(WinKey::Left), Up::Launch);
        assert_eq!(s.up(WinKey::Left), Up::Pass);
    }
    #[test]
    fn forwarded_chord_releases_normally() {
        let mut s = TapState::default();
        s.down(WinKey::Left, true);
        assert_eq!(s.pending(), Some(WinKey::Left));
        s.replayed(true);
        assert_eq!(s.up(WinKey::Left), Up::Pass);
    }
    #[test]
    fn failed_replay_does_not_create_orphan_windows_up() {
        let mut s = TapState::default();
        s.down(WinKey::Left, true);
        s.replayed(false);
        assert_eq!(s.up(WinKey::Left), Up::Consume);
        assert_eq!(s.down(WinKey::Left, true), Down::Hold);
    }
    #[test]
    fn second_win_is_a_chord() {
        let mut s = TapState::default();
        s.down(WinKey::Left, true);
        assert_eq!(s.down(WinKey::Right, true), Down::Replay(WinKey::Left));
        s.replayed(true);
        assert_eq!(s.down(WinKey::Right, false), Down::Pass);
        assert_eq!(s.up(WinKey::Left), Up::Pass);
        assert_eq!(s.up(WinKey::Right), Up::Pass);
    }
    #[test]
    fn existing_modifier_or_protected_context_passes() {
        let mut s = TapState::default();
        assert_eq!(s.down(WinKey::Right, false), Down::Pass);
        assert_eq!(s.up(WinKey::Right), Up::Pass);
    }
    #[test]
    fn orphan_release_after_mode_change_passes() {
        let mut s = TapState::default();
        s.down(WinKey::Left, true);
        s = TapState::default();
        assert_eq!(s.up(WinKey::Left), Up::Pass);
    }
}
