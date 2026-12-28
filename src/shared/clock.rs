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

/// Seconds since the epoch as `2026-12-27 09:30 UTC`.
pub fn utc_minute(seconds: u64) -> String {
    let (days, minutes) = (seconds / 86_400, seconds % 86_400 / 60);
    let is_leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    // The calendar repeats every 400 years, which have 146,097 days.
    let (mut year, mut day) = (1970 + days / 146_097 * 400, days % 146_097);
    loop {
        let length = if is_leap(year) { 366 } else { 365 };
        if day < length {
            break;
        }
        day -= length;
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < length {
            break;
        }
        day -= length;
        month += 1;
    }
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!("{year}-{month:02}-{:02} {hour:02}:{minute:02} UTC", day + 1)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_to_the_minute_in_utc() {
        for (seconds, text) in [
            (0, "1970-01-01 00:00 UTC"),
            (951_782_399, "2000-02-28 23:59 UTC"),
            (951_782_400, "2000-02-29 00:00 UTC"),
            (1_700_000_000, "2023-11-14 22:13 UTC"),
            (4_102_444_799, "2099-12-31 23:59 UTC"),
            (4_107_542_400, "2100-03-01 00:00 UTC"),
        ] {
            assert_eq!(utc_minute(seconds), text);
        }
    }
}
