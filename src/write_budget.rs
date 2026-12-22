//! Rolling, monotonic budgets for optional disk activity.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub(crate) struct Window {
    limit: usize,
    span: Duration,
    attempts: VecDeque<Instant>,
}

impl Window {
    pub(crate) fn new(limit: usize, span: Duration) -> Self {
        assert!(limit > 0);
        Self {
            limit,
            span,
            attempts: VecDeque::new(),
        }
    }

    pub(crate) fn delay(&mut self, now: Instant) -> Duration {
        while self
            .attempts
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= self.span)
        {
            self.attempts.pop_front();
        }
        if self.attempts.len() >= self.limit {
            self.span
                .saturating_sub(now.saturating_duration_since(self.attempts[0]))
        } else {
            Duration::ZERO
        }
    }

    pub(crate) fn take(&mut self, now: Instant) -> bool {
        if !self.delay(now).is_zero() {
            return false;
        }
        self.attempts.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_window_counts_attempts_and_recovers() {
        let start = Instant::now();
        let mut budget = Window::new(2, Duration::from_secs(60));
        assert!(budget.take(start));
        assert!(budget.take(start + Duration::from_secs(10)));
        assert!(!budget.take(start + Duration::from_secs(59)));
        assert_eq!(
            budget.delay(start + Duration::from_secs(59)),
            Duration::from_secs(1)
        );
        assert!(budget.take(start + Duration::from_secs(60)));
        assert!(!budget.take(start + Duration::from_secs(61)));
        assert!(budget.take(start + Duration::from_secs(70)));
    }
}
