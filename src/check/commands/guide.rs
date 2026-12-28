use super::output::Output;
use crate::check::core::engine::Exit;
use crate::config::core::key::Job;

pub fn guide(job: Job, output: &mut Output) -> Exit {
    output.answer(match job {
        Job::Intake => include_str!("guide/intake.md"),
        Job::Health => include_str!("guide/health.md"),
    });
    Exit::OK
}
