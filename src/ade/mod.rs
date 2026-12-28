//! Puts what this program needs into an agentic development environment.
#![deny(clippy::print_stderr, clippy::print_stdout)]

pub mod commands;
pub mod core;

pub use commands::cli::run_from;
