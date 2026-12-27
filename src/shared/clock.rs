use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub trait Clock {
    /// Seconds since the epoch. Can go back.
    fn now(&self) -> u64;

    /// Never goes back.
    fn instant(&self) -> Instant;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
        since_epoch.map_or(0, |elapsed| elapsed.as_secs())
    }

    fn instant(&self) -> Instant {
        Instant::now()
    }
}

pub struct Deadline<'a> {
    clock: &'a dyn Clock,
    end: Instant,
}

impl<'a> Deadline<'a> {
    pub fn after(budget: Duration, clock: &'a dyn Clock) -> Self {
        Deadline {
            clock,
            end: clock.instant() + budget,
        }
    }

    /// `None` once the time is over.
    pub fn remaining(&self) -> Option<Duration> {
        let left = self.end.saturating_duration_since(self.clock.instant());
        (!left.is_zero()).then_some(left)
    }
}
