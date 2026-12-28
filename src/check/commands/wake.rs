use super::output::Output;
use crate::check::core::engine::Exit;
use crate::check::core::wake::{Alarm, Raised};
use crate::config::core::key::Job;
use crate::shared::clock::Clock;
use crate::shared::store::{AtelierHome, StoreError};
use std::ffi::OsString;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// How `check run` was called.
pub struct RunCall {
    pub job: String,
    pub wake_on_failure: bool,
}

impl RunCall {
    /// The exit code of a run that ended with `exit`.
    /// `home` is the value of HOME. When deciding panics, a failure that may
    /// wake the agent wakes it.
    pub fn settle(
        &self,
        exit: Exit,
        home: Option<OsString>,
        clock: &dyn Clock,
        output: &mut Output,
    ) -> Exit {
        let decide = || self.decide(exit, home, clock, output);
        catch_unwind(AssertUnwindSafe(decide)).unwrap_or_else(|_| {
            output.say("경고: 알린 기록을 다루다 예상하지 못한 문제로 멈췄습니다");
            self.without_record(exit)
        })
    }

    fn wakes_on(&self, exit: Exit) -> bool {
        exit.is_failure() && self.wake_on_failure
    }

    fn without_record(&self, exit: Exit) -> Exit {
        if self.wakes_on(exit) {
            Exit::OK
        } else {
            exit
        }
    }

    fn decide(
        &self,
        exit: Exit,
        home: Option<OsString>,
        clock: &dyn Clock,
        output: &mut Output,
    ) -> Exit {
        let Ok(home) = AtelierHome::new(home) else {
            return self.without_record(exit);
        };
        let alarm = Alarm {
            home: &home,
            job: Job::parse(&self.job),
            clock,
        };
        if !exit.is_failure() || exit.is_told() {
            alarm.reset().iter().for_each(|error| warn(error, output));
            return exit;
        }
        if !self.wakes_on(exit) {
            return exit;
        }
        match alarm.raise(exit) {
            Raised::Wake => Exit::OK,
            Raised::WakeUnrecorded(error) => {
                warn(&error, output);
                Exit::OK
            }
            Raised::Quiet => exit,
        }
    }
}

fn warn(error: &StoreError, output: &mut Output) {
    output.say(&format!("경고: 고장을 알린 기록: {error}"));
}
