//! Scheduled checks: finds work without an AI agent and hands it out once.
#![deny(clippy::print_stderr, clippy::print_stdout)]

pub mod commands;
pub mod core;

pub use commands::cli::run_from;
