//! Persisted identity of Explorer windows whose visibility DesktopUI changed.
//! Process creation time prevents stale HWND/PID values from a previous
//! Explorer instance (or Windows session) from being used for recovery.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowIdentity {
    pub handle: i64,
    pub process_id: u32,
    pub process_started: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VisibilityJournal {
    pub hidden: Vec<WindowIdentity>,
    #[serde(default)]
    pub cloaked: Vec<WindowIdentity>,
}

impl VisibilityJournal {
    /// Only currently visible, verified taskbar windows are passed here.
    /// The complete journal must be persisted BEFORE hiding these windows.
    pub fn record(&mut self, windows: &[WindowIdentity]) -> bool {
        let before = self.hidden.len();
        for &window in windows {
            if !self.owns(window) {
                self.hidden.push(window);
            }
        }
        self.hidden.len() != before
    }

    pub fn record_cloak(&mut self, window: WindowIdentity) -> bool {
        if self.cloaked.contains(&window) {
            false
        } else {
            self.cloaked.push(window);
            true
        }
    }
    pub fn owns(&self, window: WindowIdentity) -> bool {
        self.hidden.contains(&window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(handle: i64, process_id: u32, process_started: u64) -> WindowIdentity {
        WindowIdentity {
            handle,
            process_id,
            process_started,
        }
    }
    #[test]
    fn primary_and_secondary_are_recorded_only_once() {
        let mut journal = VisibilityJournal::default();
        let primary = id(1, 100, 1000);
        let secondary = id(2, 100, 1000);
        assert!(journal.record(&[primary, secondary]));
        assert!(!journal.record(&[primary, secondary]));
        assert_eq!(journal.hidden.len(), 2);
    }
    #[test]
    fn restarted_explorer_is_a_distinct_identity() {
        let mut journal = VisibilityJournal::default();
        journal.record(&[id(1, 100, 1000)]);
        assert!(!journal.owns(id(1, 101, 1001)));
        assert!(!journal.owns(id(1, 100, 1001)));
        assert!(journal.record(&[id(1, 100, 1001)]));
    }
    #[test]
    fn untouched_hidden_windows_are_not_owned() {
        let mut journal = VisibilityJournal::default();
        journal.record(&[id(1, 100, 1000)]);
        assert!(!journal.owns(id(2, 100, 1000)));
    }
    #[test]
    fn previous_journal_and_cloak_roundtrip() {
        let mut j: VisibilityJournal = serde_json::from_str("{\"hidden\":[] }").unwrap();
        assert!(j.cloaked.is_empty());
        let w = id(1, 2, 3);
        assert!(j.record_cloak(w));
        assert!(!j.record_cloak(w));
        assert_eq!(
            serde_json::from_slice::<VisibilityJournal>(&serde_json::to_vec(&j).unwrap()).unwrap(),
            j
        );
    }
    #[test]
    fn journal_round_trips() {
        let mut journal = VisibilityJournal::default();
        journal.record(&[id(7, 100, 1000), id(9, 100, 1000)]);
        let bytes = serde_json::to_vec(&journal).unwrap();
        assert_eq!(
            serde_json::from_slice::<VisibilityJournal>(&bytes).unwrap(),
            journal
        );
    }
}
