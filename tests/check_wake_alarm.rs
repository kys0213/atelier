use atelier::check::core::engine::Exit;
use atelier::check::core::wake::{Alarm, Raised};
use atelier::config::core::key::Job;
use atelier::shared::clock::Clock;
use atelier::shared::store::AtelierHome;
use std::cell::Cell;
use std::time::Instant;
use tempfile::TempDir;

const NOW: u64 = 1_798_000_000;
const QUIET: u64 = 50 * 60;

struct FakeClock(Cell<u64>);

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        self.0.get()
    }

    fn instant(&self) -> Instant {
        unreachable!("an alarm reads the time of day only")
    }
}

#[test]
fn the_same_failure_is_quiet_for_fifty_minutes() {
    let folder = TempDir::new().unwrap();
    let home = AtelierHome::new(Some(folder.path().into())).unwrap();
    let clock = FakeClock(Cell::new(NOW));
    let alarm = Alarm {
        home: &home,
        job: Some(Job::Health),
        clock: &clock,
    };
    let steps = [
        (NOW, true),
        (NOW, false),
        (NOW + QUIET - 1, false),
        (NOW + QUIET, true),
        (NOW + 2 * QUIET - 1, false),
        (NOW - 1, true),
        (NOW + QUIET - 2, false),
        (NOW + QUIET - 1, true),
    ];
    for (now, wakes) in steps {
        clock.0.set(now);
        let raised = alarm.raise(Exit::FAILED);
        assert_eq!(matches!(raised, Raised::Wake), wakes, "{now}");
    }
}
