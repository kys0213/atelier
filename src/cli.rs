//! Top-level atelier clap router. Dispatches `atelier <subsystem> <args...>` by
//! re-parsing the trailing args with each subsystem's own clap surface, so each
//! subsystem owns its argument grammar, `--help` and `--version`.

use clap::Parser;

#[derive(Parser)]
#[command(
    name = "atelier",
    version,
    about = "Unified development workflow CLI (ade, check, config, drift, code-style, git, session, orchestrator, plugins, status)"
)]
pub struct AtelierCli {
    #[command(subcommand)]
    pub command: AtelierCommand,
}

#[derive(clap::Subcommand)]
pub enum AtelierCommand {
    /// Automations in Orca that run the checks (plugin install / uninstall)
    #[command(disable_help_flag = true)]
    Ade {
        /// Arguments forwarded verbatim to the ade subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Scheduled checks that answer with the exit code (run / baseline / preview / due / ack / guide)
    #[command(disable_help_flag = true)]
    Check {
        /// Arguments forwarded verbatim to the check subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Settings of this computer (get / set / list)
    #[command(disable_help_flag = true)]
    Config {
        /// Arguments forwarded verbatim to the config subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Setup-copied artifact drift judgement and re-sync
    #[command(disable_help_flag = true)]
    Drift {
        /// Arguments forwarded verbatim to the drift subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Project-scope code-style rule install, update and drift check
    #[command(disable_help_flag = true)]
    CodeStyle {
        /// Arguments forwarded verbatim to the code-style subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// git-utils workflow automation CLI
    #[command(disable_help_flag = true)]
    Git {
        /// Arguments forwarded verbatim to the git subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Session-scoped hook helpers (push-check / ensure-env)
    #[command(disable_help_flag = true)]
    Session {
        /// Arguments forwarded verbatim to the session subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Orchestrator dispatch-rule checks for function hooks (spawn-check / compact-note)
    #[command(disable_help_flag = true)]
    Orchestrator {
        /// Arguments forwarded verbatim to the orchestrator subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Skills and rules for coding agents (install / update / uninstall / status)
    #[command(disable_help_flag = true)]
    Plugins {
        /// Arguments forwarded verbatim to the plugins subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Show the CLI version, the automations in Orca, what is installed for
    /// coding agents, and whether an old atelier plugin can overwrite this CLI
    #[command(disable_help_flag = true)]
    Status {
        /// Arguments forwarded verbatim to the status subsystem
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// Returns the process exit code of the selected subsystem.
pub fn run() -> i32 {
    let cli = AtelierCli::parse();
    match cli.command {
        AtelierCommand::Ade { args } => {
            let argv = std::iter::once("ade".to_string()).chain(args);
            crate::ade::run_from(argv)
        }
        AtelierCommand::Check { args } => {
            let argv = std::iter::once("check".to_string()).chain(args);
            crate::check::run_from(argv)
        }
        AtelierCommand::Config { args } => {
            let argv = std::iter::once("config".to_string()).chain(args);
            crate::config::run_from(argv)
        }
        AtelierCommand::Drift { args } => {
            let argv = std::iter::once("drift".to_string()).chain(args);
            crate::drift::run_from(argv)
        }
        AtelierCommand::CodeStyle { args } => {
            let argv = std::iter::once("code-style".to_string()).chain(args);
            crate::code_style::run_from(argv)
        }
        AtelierCommand::Git { args } => {
            let argv = std::iter::once("git".to_string()).chain(args);
            crate::git::run_from(argv)
        }
        AtelierCommand::Session { args } => {
            let argv = std::iter::once("session".to_string()).chain(args);
            crate::session::run_from(argv)
        }
        AtelierCommand::Orchestrator { args } => {
            let argv = std::iter::once("orchestrator".to_string()).chain(args);
            crate::orchestrator::run_from(argv)
        }
        AtelierCommand::Plugins { args } => {
            let argv = std::iter::once("plugins".to_string()).chain(args);
            crate::plugins::run_from(argv)
        }
        AtelierCommand::Status { args } => {
            let argv = std::iter::once("status".to_string()).chain(args);
            crate::status::run_from(argv)
        }
    }
}
