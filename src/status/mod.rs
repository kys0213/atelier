//! Status subsystem: reports whether this machine is ready for the current
//! atelier CLI.

pub mod commands;
pub mod core;

pub use commands::cli::run_from;
