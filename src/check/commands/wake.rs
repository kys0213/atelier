use super::output::Output;
use crate::check::core::engine::Exit;
use crate::check::core::wake::{Alarm, Raised};
use crate::config::core::key::Job;
use crate::shared::clock::SystemClock;
use crate::shared::store::{AtelierHome, StoreError};

/// How `check run` was called.
pub struct RunCall {
    pub job: String,
    pub wake_on_failure: bool,
}

impl RunCall {
    /// The exit code of a run that ended with `exit`.
    pub fn settle(&self, exit: Exit, output: &mut Output) -> Exit {
        let wakes = exit.is_failure() && self.wake_on_failure;
        let Ok(home) = AtelierHome::new(std::env::var_os("HOME")) else {
            return if wakes { Exit::OK } else { exit };
        };
        let alarm = Alarm {
            home: &home,
            job: Job::parse(&self.job),
            clock: &SystemClock,
        };
        if !exit.is_failure() || exit.is_told() {
            alarm.reset().iter().for_each(|error| warn(error, output));
            return exit;
        }
        if !wakes {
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
