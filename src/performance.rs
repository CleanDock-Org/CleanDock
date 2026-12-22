//! Local performance policy. No keyboard capture or activity history on disk.
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

pub(crate) const CHECK_INTERVAL: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    #[default]
    Adaptive,
    Quality,
    Balanced,
    Lightweight,
    BatterySaver,
}
impl Profile {
    pub(crate) const ALL: [Self; 5] = [
        Self::Adaptive,
        Self::Quality,
        Self::Balanced,
        Self::Lightweight,
        Self::BatterySaver,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptive (recommended)",
            Self::Quality => "High quality",
            Self::Balanced => "Balanced",
            Self::Lightweight => "Lightweight",
            Self::BatterySaver => "Battery saver",
        }
    }
    pub(crate) fn constrained(self) -> bool {
        matches!(self, Self::Lightweight | Self::BatterySaver)
    }
}

pub(crate) struct Activity {
    started: Instant,
    checked: Instant,
    recent: HashMap<isize, Instant>,
    dormant: HashSet<isize>,
    pub(crate) user_idle: bool,
}
impl Activity {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            started: now,
            checked: now,
            recent: HashMap::new(),
            dormant: HashSet::new(),
            user_idle: false,
        }
    }
    pub(crate) fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.checked) >= CHECK_INTERVAL
    }
    // Called only for observed pointer movement/foreground changes; no extra polling.
    pub(crate) fn activate(&mut self, display: Option<isize>, now: Instant) {
        self.user_idle = false;
        if let Some(display) = display {
            self.recent.insert(display, now);
            self.dormant.remove(&display);
        }
    }
    pub(crate) fn sample(
        &mut self,
        now: Instant,
        input_idle: Option<Duration>,
        displays: &[isize],
        active: Option<isize>,
    ) {
        self.checked = now;
        self.user_idle = input_idle.is_some_and(|idle| idle >= CHECK_INTERVAL);
        self.recent.retain(|key, _| displays.contains(key));
        self.dormant.retain(|key| displays.contains(key));
        for &display in displays {
            if !self.user_idle && active == Some(display) {
                self.recent.insert(display, now);
                self.dormant.remove(&display);
            } else if now
                .saturating_duration_since(*self.recent.get(&display).unwrap_or(&self.started))
                >= CHECK_INTERVAL
            {
                self.dormant.insert(display);
            }
        }
    }
    pub(crate) fn dormant(&self, display: isize) -> bool {
        self.dormant.contains(&display)
    }
    pub(crate) fn count(&self) -> usize {
        self.dormant.len()
    }
    pub(crate) fn reset(&mut self, now: Instant) {
        *self = Self::new(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_sleep_before_five_minutes_and_wake_is_immediate() {
        let start = Instant::now();
        let mut a = Activity::new(start);
        assert!(!a.due(start + Duration::from_secs(299)));
        assert!(a.due(start + CHECK_INTERVAL));
        a.sample(
            start + CHECK_INTERVAL,
            Some(Duration::from_secs(10)),
            &[1, 2],
            Some(1),
        );
        assert!(!a.dormant(1));
        assert!(a.dormant(2));
        a.activate(Some(2), start + CHECK_INTERVAL);
        assert!(!a.dormant(2));
    }
    #[test]
    fn idle_session_is_not_a_freeze() {
        let now = Instant::now();
        let mut a = Activity::new(now);
        a.sample(now + CHECK_INTERVAL, Some(CHECK_INTERVAL), &[1], Some(1));
        assert!(a.user_idle);
        a.activate(Some(1), now + CHECK_INTERVAL);
        assert!(!a.user_idle);
    }
}
