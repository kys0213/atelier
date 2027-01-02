use crate::git::commands;
use crate::git::commands::codex_input::CodexTool;
use crate::git::commands::guard::{GuardTargetKind, HookPayload};
use crate::git::commands::guard_setup::{GuardSetupDeps, GuardSetupInput};
use crate::git::commands::hook::{create_hook_command, HookAction, HookFs};
use crate::git::commands::user_folders::UserFolders;
use crate::git::core::git::{create_git_service, RealGitServiceFactory};
use crate::git::core::github::create_github_service;
use crate::git::core::guard::{create_guard_service, unreadable_reason};
use crate::git::core::installed_cli::RealInstalledCli;
use crate::git::core::pr_guard::create_pr_guard_service;
use crate::git::core::repo_layout::resolve_project_dir;
use crate::git::types::{
    CmdResult, GuardCommandTarget, GuardDecision, GuardInputFormat, GuardSetupOutput, GuardTarget,
    GuardVerdict, HookListInput, HookRegisterInput, HookScope, HookUnregisterInput, OnFailure,
    OpaqueExecPolicy, ReviewsInput,
};
use crate::plugins::commands::alongside::Found;
use crate::shared::agent::Agent;
use crate::shared::process::{default_project_dir, read_stdin_raw};
use crate::shared::replace::replace_file;
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;

#[derive(Parser)]
#[command(
    name = "git",
    version,
    about = "Git workflow automation CLI (ported from git-utils)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Query unresolved PR review threads
    Reviews { pr_number: Option<i64> },
    /// Tool guard (agent hook): branch protection or PR duplicate check
    Guard {
        /// write | commit | pr
        target: Option<String>,
        #[arg(long = "project-dir")]
        project_dir: Option<String>,
        #[arg(long = "create-branch-script")]
        create_branch_script: Option<String>,
        #[arg(long = "default-branch")]
        default_branch: Option<String>,
        #[arg(long = "protected-branches")]
        protected_branches: Option<String>,
        /// Protected-branch policy for commands whose effect can't be inspected
        #[arg(long = "opaque-exec", value_enum, default_value_t = OpaqueExecPolicy::Block)]
        opaque_exec: OpaqueExecPolicy,
        /// Read the hook input of this agent instead of Claude Code's
        #[arg(long = "input", value_enum)]
        input: Option<GuardInputFormat>,
    },
    /// Deprecated alias of `guard pr`
    #[command(name = "pr-guard")]
    PrGuard,
    /// Manage Claude Code hooks in settings.json
    Hook {
        /// register | unregister | list
        sub: Option<String>,
        /// positional args for the subcommand
        args: Vec<String>,
        /// register: seconds the hook may run
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        timeout: Option<i64>,
        /// register: what Claude Code does when the hook fails or times out
        #[arg(long = "on-failure", value_enum)]
        on_failure: Option<OnFailure>,
        #[arg(long = "project-dir")]
        project_dir: Option<String>,
    },
    /// Install atelier's Claude Code integration
    Setup {
        #[command(subcommand)]
        target: SetupCommand,
    },
}

#[derive(Subcommand)]
pub enum SetupCommand {
    /// Register the write/commit guard hooks and bring older registrations up to date
    Guard {
        /// Repository the guards protect — anchors warm-up and detection. To add
        /// guards to `--scope project` it must be the top folder of a repository
        /// or in none
        #[arg(long = "project-dir")]
        project_dir: String,
        /// Settings file to write: `user` (in `$CLAUDE_CONFIG_DIR`, or in
        /// `$HOME/.claude` when that is not set) or `project`
        #[arg(long = "scope", value_enum)]
        scope: HookScope,
        /// Only rewrite the registrations that are there and add none
        #[arg(long = "existing-only")]
        existing_only: bool,
        /// Report the planned change without writing settings.json
        #[arg(long = "dry-run")]
        dry_run: bool,
    },
}

/// Keeps the record of `atelier plugins` true.
fn set_up_guard(deps: &GuardSetupDeps, input: &GuardSetupInput) -> CmdResult<GuardSetupOutput> {
    let warn = |why: &str| eprintln!("경고: {why}");
    let is_of_user = input.scope == HookScope::User && !input.dry_run;
    let installed = match is_of_user.then(Found::now) {
        None | Some(Ok(Found::Nothing)) => None,
        Some(Ok(Found::Unreadable(why))) => {
            warn(&why);
            None
        }
        Some(Ok(Found::Installed(installed))) => Some(installed),
        Some(Err(why)) => return CmdResult::Err(why),
    };
    let result = commands::guard_setup::run(deps, input);
    if let (Some(installed), CmdResult::Ok(done)) = (installed, &result) {
        if let Err(why) = installed.record_guards(&done.settings_path, !input.existing_only) {
            warn(&why);
        }
    }
    result
}

struct RealHookFs;

impl HookFs for RealHookFs {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let file = Path::new(path);
        match std::fs::read_to_string(file) {
            Ok(content) => Ok(Some(content)),
            Err(e) if e.kind() == ErrorKind::NotFound && !file.is_symlink() => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }

    fn replace(&self, path: &str, before: Option<&str>, after: &str) -> Result<(), String> {
        // A rename does not need write permission on the file it replaces.
        if before.is_some() {
            OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|e| format!("{path}: {e}"))?;
        }
        replace_file(Path::new(path), before, after).map_err(|e| e.to_string())
    }
}

fn guard_exit(decision: GuardDecision) -> i32 {
    if let Some(json) = decision.ask_stdout() {
        println!("{json}");
    }
    if let Some(reason) = decision.stderr_message() {
        eprintln!("{reason}");
    }
    decision.exit_code()
}

fn output<T: Serialize>(result: CmdResult<T>) -> i32 {
    match result {
        CmdResult::Ok(data) => {
            let json = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "null".to_string());
            println!("{json}");
            0
        }
        CmdResult::Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    }
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let argv: Vec<OsString> = argv.into_iter().map(Into::into).collect();
    match Cli::try_parse_from(&argv) {
        Ok(cli) => run(cli),
        Err(error) if error.use_stderr() && calls_a_guard(&argv) => {
            let _ = error.print();
            not_checked()
        }
        Err(error) => error.exit(),
    }
}

fn calls_a_guard(argv: &[OsString]) -> bool {
    argv.get(1)
        .is_some_and(|command| command == "guard" || command == "pr-guard")
}

/// Both agents read exit 2 of a hook as a decision to block, so a call that a
/// guard could not start on ends with another code.
fn not_checked() -> i32 {
    let _ = writeln!(
        io::stderr(),
        "[atelier guard] 인자가 틀려서 이번 호출을 검사하지 않았습니다."
    );
    1
}

/// The error is the exit code of a call without a target to judge.
fn codex_target(kind: GuardTargetKind, opaque_exec: OpaqueExecPolicy) -> Result<GuardTarget, i32> {
    let tool = CodexTool::guarded_by(kind, opaque_exec).map_err(|why| {
        let _ = writeln!(io::stderr(), "error: {why}\n");
        not_checked()
    })?;
    tool.target(&read_stdin_raw()).map_err(|why| {
        guard_exit(GuardDecision {
            verdict: GuardVerdict::Block,
            reason: Some(unreadable_reason(Agent::Codex, &why)),
        })
    })
}

pub fn run(cli: Cli) -> i32 {
    // No subcommand: usage and exit 0, not clap's missing-subcommand error
    // (exit 2).
    let command = match cli.command {
        Some(c) => c,
        None => {
            use clap::CommandFactory;
            let _ = Cli::command().print_help();
            println!();
            return 0;
        }
    };

    match command {
        Commands::Reviews { pr_number } => {
            let github = create_github_service(None);
            let deps = commands::reviews::ReviewsDeps { github: &github };
            let input = ReviewsInput { pr_number };
            output(commands::reviews::run(&deps, &input))
        }
        Commands::Guard {
            target,
            project_dir,
            create_branch_script,
            default_branch,
            protected_branches,
            opaque_exec,
            input,
        } => {
            let kind = match target.as_deref().and_then(GuardTargetKind::parse) {
                Some(kind) => kind,
                None => {
                    let found = match target {
                        Some(name) => format!("모르는 대상입니다: {name:?}"),
                        None => "대상이 없습니다".to_string(),
                    };
                    let _ = writeln!(io::stderr(), "error: {found}\n\nUsage: atelier git guard <write|commit|pr> --project-dir=<p> --create-branch-script=<s>\n");
                    return not_checked();
                }
            };
            let project_dir = default_project_dir(project_dir);
            let (agent, target, project_dir) = match input {
                None => {
                    let payload = HookPayload::parse(&read_stdin_raw());
                    (Agent::ClaudeCode, kind.into_target(payload), project_dir)
                }
                Some(GuardInputFormat::Codex) => match codex_target(kind, opaque_exec) {
                    Ok(target) => {
                        let project = resolve_project_dir(&project_dir).display().to_string();
                        (Agent::Codex, GuardCommandTarget::Branch(target), project)
                    }
                    Err(code) => return code,
                },
            };
            let protected = protected_branches.map(|raw| {
                raw.split(',')
                    .map(|b| b.trim().to_string())
                    .filter(|b| !b.is_empty())
                    .collect::<Vec<_>>()
            });
            let create_branch_script = create_branch_script.unwrap_or_default();
            let git = create_git_service(Some(project_dir.clone()));
            let branch_guard = create_guard_service(&git, &RealGitServiceFactory);
            let github = create_github_service(None);
            // `gh` infers the repository from its cwd, so git is asked there too.
            let git_here = create_git_service(None);
            let pr_guard = create_pr_guard_service(&git_here, &github);
            let deps = commands::guard::GuardCommandDeps {
                branch_guard: &branch_guard,
                pr_guard: &pr_guard,
            };
            let input = commands::guard::GuardCommandInput {
                agent,
                target,
                project_dir,
                create_branch_script,
                default_branch,
                protected_branches: protected,
                opaque_exec,
                home: std::env::var("HOME").ok(),
            };
            guard_exit(commands::guard::run(&deps, &input))
        }
        Commands::PrGuard => {
            let github = create_github_service(None);
            let git = create_git_service(None);
            let pr_guard = create_pr_guard_service(&git, &github);
            let payload = HookPayload::parse(&read_stdin_raw());
            guard_exit(commands::guard::check_pr(&pr_guard, payload.command))
        }
        Commands::Hook {
            sub,
            args,
            timeout,
            on_failure,
            project_dir,
        } => {
            let Some(action) = sub.as_deref().and_then(HookAction::parse) else {
                eprintln!("Usage: atelier git hook <register|unregister|list> [args...]");
                return 1;
            };
            if let Err(refusal) = action.refuse_options(timeout, on_failure) {
                eprintln!("Error: {refusal}");
                return 2;
            }
            if let Err(refusal) = action.refuse_extra(&args) {
                return output::<()>(CmdResult::Err(refusal));
            }
            let handled = default_project_dir(project_dir.clone());
            if let Some(warning) = UserFolders::from_env().unread_settings_warning(&handled) {
                eprintln!("경고: {warning}");
            }
            let fs = RealHookFs;
            let hook = create_hook_command(&fs);
            let mut args = args.into_iter();
            match action {
                HookAction::Register => {
                    let input = HookRegisterInput {
                        hook_type: args.next().unwrap_or_default(),
                        matcher: args.next().unwrap_or_default(),
                        command: args.next().unwrap_or_default(),
                        timeout,
                        on_failure,
                        project_dir,
                    };
                    output(hook.register(&input).unwrap_or_else(CmdResult::Err))
                }
                HookAction::Unregister => {
                    let input = HookUnregisterInput {
                        hook_type: args.next().unwrap_or_default(),
                        command: args.next().unwrap_or_default(),
                        project_dir,
                    };
                    output(hook.unregister(&input).unwrap_or_else(CmdResult::Err))
                }
                HookAction::List => {
                    let input = HookListInput {
                        hook_type: args.next(),
                        project_dir,
                    };
                    output(hook.list(&input).unwrap_or_else(CmdResult::Err))
                }
            }
        }
        Commands::Setup { target } => match target {
            SetupCommand::Guard {
                project_dir,
                scope,
                existing_only,
                dry_run,
            } => {
                // `gh` infers the repository from the remote of its cwd.
                let git = create_git_service(Some(project_dir.clone()));
                let github = create_github_service(Some(project_dir.clone()));
                let fs = RealHookFs;
                let hook = create_hook_command(&fs);
                let installed = RealInstalledCli::new(std::env::var_os("HOME"));
                let deps = GuardSetupDeps {
                    warmer: &git,
                    git: &git,
                    gh: &github,
                    installed: &installed,
                    hook: &hook,
                };
                let input = GuardSetupInput {
                    project_dir,
                    scope,
                    existing_only,
                    dry_run,
                    user: UserFolders::from_env(),
                };
                let result = set_up_guard(&deps, &input);
                if let CmdResult::Ok(done) = &result {
                    for warning in &done.warnings {
                        eprintln!("경고: {warning}");
                    }
                }
                output(result)
            }
        },
    }
}
