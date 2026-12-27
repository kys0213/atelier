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

/// The date and time in the time zone of this computer, without the date when
/// it is the one of `now`. Both are seconds since the epoch.
pub fn local_time(at: u64, now: u64) -> String {
    let (Some(then), Some(today)) = (local(at), local(now)) else {
        return format!("epoch {at}");
    };
    let date = |time: &libc::tm| (time.tm_year, time.tm_mon, time.tm_mday);
    let clock = format!("{:02}:{:02}", then.tm_hour, then.tm_min);
    if date(&then) == date(&today) {
        return clock;
    }
    let (year, month, day) = date(&then);
    format!("{}-{:02}-{day:02} {clock}", year + 1900, month + 1)
}

fn local(seconds: u64) -> Option<libc::tm> {
    let seconds = libc::time_t::try_from(seconds).ok()?;
    let mut time = std::mem::MaybeUninit::uninit();
    // SAFETY: both pointers are valid, and `localtime_r` fills `time` unless it
    // gives null.
    unsafe {
        let filled = libc::localtime_r(&seconds, time.as_mut_ptr());
        (!filled.is_null()).then(|| time.assume_init())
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
