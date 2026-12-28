use super::engine::Exit;
use crate::config::core::key::Job;
use crate::shared::clock::Clock;
use crate::shared::store::{AtelierHome, Stamp, StoreError};

/// Shorter than the hour between two runs of `health`, which may start early.
const QUIET: u64 = 50 * 60;

const FAILURES: [Exit; 3] = [Exit::BAD_CONFIG, Exit::LEDGER, Exit::FAILED];

/// Written by the registered command when this program cannot answer.
const NO_ANSWER: &str = "cli";

/// Decides whether a failed run wakes the agent. Each exit code of each job is
/// recorded on its own.
pub struct Alarm<'a> {
    pub home: &'a AtelierHome,
    /// `None` for a name that is not a job.
    pub job: Option<Job>,
    pub clock: &'a dyn Clock,
}

#[derive(Debug)]
pub enum Raised {
    Wake,
    /// The next failure wakes the agent too.
    WakeUnrecorded(StoreError),
    /// The agent was woken a short while ago.
    Quiet,
}

impl Alarm<'_> {
    pub fn raise(&self, failure: Exit) -> Raised {
        let stamp = self.stamp(failure);
        let now = self.clock.now();
        let age = stamp.read().and_then(|at| now.checked_sub(at));
        if age.is_some_and(|age| age < QUIET) {
            return Raised::Quiet;
        }
        match stamp.write(now) {
            Ok(()) => Raised::Wake,
            Err(error) => Raised::WakeUnrecorded(error),
        }
    }

    /// After a run that ended well, the next failure wakes the agent at once.
    /// The registered command that writes `NO_ANSWER` runs `health`. Returns what
    /// could not be removed.
    pub fn reset(&self) -> Vec<StoreError> {
        let own = FAILURES.into_iter().map(|failure| self.stamp(failure));
        let answers = self.job == Some(Job::Health);
        let all = own.chain(answers.then(|| self.home.stamp("wake", NO_ANSWER)));
        all.filter_map(|stamp| stamp.remove().err()).collect()
    }

    fn stamp(&self, failure: Exit) -> Stamp {
        let job = self.job.map_or("unknown", Job::name);
        let name = format!("{job}-{}", failure.code());
        self.home.stamp("wake", &name)
    }
}
