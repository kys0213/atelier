//! The hook command that runs a guard, and reading back the ones atelier made.

use crate::git::core::guard::protection_rule;
use crate::git::types::{DefaultBranchSource, DetectedBranch, GuardTargetKind, HookScope};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Expanded by the shell when the hook fires.
const PROJECT_DIR_ARG: &str = r#"--project-dir "${CLAUDE_PROJECT_DIR:-.}""#;

const PROJECT_DIR_FLAG: &str = "--project-dir";
const DEFAULT_BRANCH_FLAG: &str = "--default-branch";
const OPAQUE_EXEC_FLAG: &str = "--opaque-exec";
const PROTECTED_BRANCHES_FLAG: &str = "--protected-branches";
/// They add protection or only change the message.
const HARMLESS_FLAGS: [&str; 2] = [PROTECTED_BRANCHES_FLAG, "--create-branch-script"];

const FOUND_ON_PATH: &str = "atelier git ";
const INSTALLED: &str = r#""$HOME"/.local/bin/atelier git "#;

const IF_INSTALLED: &str =
    r#"if [ -e "$HOME"/.local/bin/atelier ] || [ -L "$HOME"/.local/bin/atelier ]; then "#;
const OTHERWISE_WARN: &str = r#"; else echo '{"systemMessage":""#;
const END_WARN: &str = r#""}'; fi"#;

const ON_FAILURE: &str = " || { c=$?; [ $c = 2 ] || echo '";
const END_ON_FAILURE: &str = "' >&2; exit 2; }";

const FAILED: &str = "[atelier guard] ~/.local/bin/atelier 를 실행하지 못해 막았습니다. Claude 밖의 터미널에서 다시 설치하거나(https://github.com/kys0213/atelier), 편집기로 ";
const FAILED_USER_FILE: &str =
    "~/.claude/settings.json(CLAUDE_CONFIG_DIR 를 쓰면 그 폴더의 settings.json)";
const FAILED_PROJECT_FILE: &str = "이 저장소의 .claude/settings.json";
const FAILED_END: &str =
    " 의 hooks.PreToolUse 에서 atelier git guard 가 든 항목을 지워 guard 를 끄세요.";
const NOT_INSTALLED: &str = "[atelier guard] 이 컴퓨터에 ~/.local/bin/atelier 가 없어서 브랜치 보호 없이 진행합니다. 설치: https://github.com/kys0213/atelier";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Started by name from PATH; a failure lets the tool call through.
    OnPath,
    Installed,
    /// A plain call in a spelling atelier does not write; a failure lets the
    /// tool call through.
    Foreign,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardCommand {
    pub target: GuardTargetKind,
    pub form: Form,
    /// Shell words, spelled as they were found.
    args: Vec<String>,
}

impl GuardCommand {
    pub fn new(target: GuardTargetKind, default_branch: Option<&DetectedBranch>) -> Self {
        let mut args = words(PROJECT_DIR_ARG);
        if let Some(branch) = default_branch {
            args.extend([DEFAULT_BRANCH_FLAG.to_string(), branch.as_str().to_string()]);
        }
        GuardCommand {
            target,
            form: Form::Installed,
            args,
        }
    }

    /// `None` for any command atelier did not make, such as one of its own that
    /// was wrapped in another command.
    pub fn parse(command: &str) -> Option<Self> {
        let command = command.trim();
        let (call, form) = if let Some(call) = command.strip_prefix(FOUND_ON_PATH) {
            (call, Form::OnPath)
        } else {
            let body = match command.strip_prefix(IF_INSTALLED) {
                Some(rest) => strip_message(rest, OTHERWISE_WARN, END_WARN)?,
                None => command,
            };
            let call = strip_message(body, ON_FAILURE, END_ON_FAILURE)?;
            (call.strip_prefix(INSTALLED)?, Form::Installed)
        };
        let captures = CALL.captures(call)?;
        let target = captures.get(1).map_or("pr", |target| target.as_str());
        Some(GuardCommand {
            target: GuardTargetKind::parse(target)?,
            form,
            args: words(&captures[2]),
        })
    }

    pub fn render(&self, scope: HookScope) -> String {
        let mut call = format!("{INSTALLED}guard {}", self.target.as_str());
        for arg in &self.args {
            call.push(' ');
            call.push_str(arg);
        }
        let file = match scope {
            HookScope::User => FAILED_USER_FILE,
            HookScope::Project => FAILED_PROJECT_FILE,
        };
        let guarded = format!("{call}{ON_FAILURE}{FAILED}{file}{FAILED_END}{END_ON_FAILURE}");
        match scope {
            HookScope::User => guarded,
            HookScope::Project => {
                format!("{IF_INSTALLED}{guarded}{OTHERWISE_WARN}{NOT_INSTALLED}{END_WARN}")
            }
        }
    }

    /// The branch that every project the hook runs for is taken to have as its
    /// default. `None` when git is asked, or when only the shell knows the name.
    pub fn fixed_default_branch(&self) -> Option<String> {
        let options = self.options()?;
        let value = |flag| options.get(flag).map(|value| unquoted(value));
        let is_for_one_folder = value(PROJECT_DIR_FLAG).is_some_and(|dir| dir.starts_with('/'));
        value(DEFAULT_BRANCH_FLAG)
            .map(|branch| branch.trim().to_string())
            .filter(|branch| !branch.is_empty() && !branch.contains('$'))
            .filter(|_| self.target != GuardTargetKind::Pr && !is_for_one_folder)
    }

    /// Whether `branch` is protected although `fixed` is taken for the default.
    pub fn protects_beside(&self, fixed: &str, branch: &str) -> bool {
        let options = self.options().unwrap_or_default();
        let extras: Option<Vec<String>> = options.get(PROTECTED_BRANCHES_FLAG).map(|names| {
            let names = unquoted(names);
            names.split(',').map(|name| name.trim().into()).collect()
        });
        protection_rule(
            branch,
            fixed,
            DefaultBranchSource::Pinned,
            extras.as_deref(),
        )
        .is_some()
    }

    /// Whether this blocks every call that `other` blocks. `other` has only
    /// atelier's own arguments.
    pub fn protects_as_much_as(&self, other: &GuardCommand) -> bool {
        let (Some(mine), Some(others)) = (self.options(), other.options()) else {
            return false;
        };
        let own_dir = words(PROJECT_DIR_ARG).pop();
        self.target == other.target
            && mine.iter().all(|(&flag, &value)| match flag {
                PROJECT_DIR_FLAG => Some(value) == own_dir.as_deref(),
                OPAQUE_EXEC_FLAG => self.target != GuardTargetKind::Commit || value == "block",
                DEFAULT_BRANCH_FLAG => true,
                _ => HARMLESS_FLAGS.contains(&flag),
            })
            && (mine.contains_key(PROJECT_DIR_FLAG) || !others.contains_key(PROJECT_DIR_FLAG))
            && mine.get(DEFAULT_BRANCH_FLAG) == others.get(DEFAULT_BRANCH_FLAG)
    }

    /// The value of each flag, or `None` when the arguments are not flags with
    /// one value each.
    fn options(&self) -> Option<BTreeMap<&str, &str>> {
        let mut options = BTreeMap::new();
        let mut args = self.args.iter();
        while let Some(arg) = args.next() {
            let (flag, value) = match arg.split_once('=') {
                Some(parts) => parts,
                None => (arg.as_str(), args.next()?.as_str()),
            };
            let is_new = options.insert(flag, value).is_none();
            if !is_new || !flag.starts_with("--") {
                return None;
            }
        }
        Some(options)
    }

    fn args_without_default_branch(&self) -> Vec<String> {
        let mut rest = Vec::new();
        let mut args = self.args.iter();
        while let Some(arg) = args.next() {
            match arg.strip_prefix(DEFAULT_BRANCH_FLAG) {
                Some("") => {
                    args.next();
                }
                Some(value) if value.starts_with('=') => {}
                _ => rest.push(arg.clone()),
            }
        }
        rest
    }

    /// Also with a name that only the shell knows.
    pub fn names_default_branch(&self) -> bool {
        self.args_without_default_branch().len() != self.args.len()
    }

    /// Nothing in the arguments but what atelier itself writes.
    pub fn has_only_own_args(&self) -> bool {
        let rest = self.args_without_default_branch();
        rest.is_empty() || rest == words(PROJECT_DIR_ARG)
    }
}

fn unquoted(word: &str) -> String {
    word.replace(['"', '\''], "")
}

/// `text` without its trailing `open`, single-quoted message and `close`. The
/// message is free to differ: another version may have written it.
fn strip_message<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let (head, message) = text.strip_suffix(close)?.rsplit_once(open)?;
    (!message.contains('\'')).then_some(head)
}

/// One word that means the same wherever it stands in a simple command: no
/// operator, comment, glob or command substitution.
static WORD: LazyLock<String> = LazyLock::new(|| {
    let plain = r"[\p{Alphabetic}\p{N}_./:=,@%+-]";
    let variable =
        format!(r"\$(?:[A-Za-z_][A-Za-z0-9_]*|\{{[A-Za-z_][A-Za-z0-9_]*(?::-{plain}*)?\}})");
    format!(r#"(?:{plain}|{variable}|'[^']*'|"(?:{plain}| |{variable})*")+"#)
});

static CALL: LazyLock<Regex> = LazyLock::new(|| {
    let word = &*WORD;
    Regex::new(&format!(
        r"^(?:guard (write|commit|pr)|pr-guard)((?: +{word})*)$"
    ))
    .unwrap()
});

fn words(args: &str) -> Vec<String> {
    static ONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&WORD).unwrap());
    ONE.find_iter(args)
        .map(|word| word.as_str().to_string())
        .collect()
}

/// Whether a command atelier did not make may still run a guard somewhere.
pub fn mentions_guard(command: &str) -> bool {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"atelier\s+git\s+(?:guard|pr-guard)\b").unwrap());
    NAME.is_match(&unquoted(command))
}

/// The guard that a command runs and passes the result of on, when it is a
/// plain call of atelier in a spelling that atelier does not write.
pub fn plain_guard(command: &str) -> Option<GuardCommand> {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        let word = &*WORD;
        let gap = r"[ \t]+";
        Regex::new(&format!(
            r"^(~/\.local/bin/atelier|{word}){gap}git{gap}(?:guard{gap}(write|commit|pr)|pr-guard)((?:{gap}{word})*)$"
        ))
        .unwrap()
    });
    let captures = PLAIN.captures(command.trim())?;
    let program = &captures[1];
    let is_expanded = !(program.contains('$') && program.contains('\''));
    let program = unquoted(program);
    let is_atelier = program == "atelier"
        || ["/", "~/", "$HOME/", "${HOME}/"]
            .iter()
            .any(|start| program.starts_with(start))
            && program.ends_with("/.local/bin/atelier");
    if !is_expanded || !is_atelier {
        return None;
    }
    let target = captures.get(2).map_or("pr", |target| target.as_str());
    Some(GuardCommand {
        target: GuardTargetKind::parse(target)?,
        form: Form::Foreign,
        args: words(&captures[3]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOPES: [HookScope; 2] = [HookScope::User, HookScope::Project];

    fn parse(command: &str) -> GuardCommand {
        GuardCommand::parse(command).unwrap_or_else(|| panic!("not recognised: {command}"))
    }

    #[test]
    fn arguments_survive_every_form() {
        for args in [
            "",
            r#" --project-dir "${CLAUDE_PROJECT_DIR:-.}""#,
            r#" --project-dir "${CLAUDE_PROJECT_DIR:-.}" --default-branch main"#,
            r#" --project-dir "$CLAUDE_PROJECT_DIR" --opaque-exec ask"#,
            " --project-dir=${CLAUDE_PROJECT_DIR:-.} --create-branch-script='atelier git branch'",
            " --project-dir=/Users/나/repo --protected-branches=release,stage",
            r#" --create-branch-script "git switch -c" --create-branch-script='a; b | c'"#,
        ] {
            for target in ["write", "commit", "pr"] {
                let old = parse(&format!("atelier git guard {target}{args}"));
                assert_eq!(old.form, Form::OnPath);
                for scope in SCOPES {
                    let command = old.render(scope);
                    assert!(command.contains(&format!("atelier git guard {target}{args}")));
                    let new = parse(&command);
                    assert_eq!(new.form, Form::Installed);
                    assert_eq!((new.target, &new.args), (old.target, &old.args));
                    assert_eq!(new.render(scope), command);
                }
            }
        }
    }

    #[test]
    fn pr_guard_is_read_as_guard_pr() {
        let command = parse("atelier git pr-guard").render(HookScope::User);
        assert!(command.starts_with(r#""$HOME"/.local/bin/atelier git guard pr || "#));
    }

    #[test]
    fn a_message_of_another_version_is_still_recognised() {
        for scope in SCOPES {
            let current = GuardCommand::new(GuardTargetKind::Write, None).render(scope);
            let other = current.replace("[atelier guard] ", "[atelier guard] 예전 문구 ");
            assert_ne!(other, current);
            assert_eq!(parse(&other).render(scope), current);
        }
    }

    #[test]
    fn commands_changed_beyond_their_arguments_are_not_recognised() {
        let new = GuardCommand::new(GuardTargetKind::Write, None).render(HookScope::User);
        for command in [
            "atelier git guard write || true",
            "atelier git guard write; true",
            "atelier git guard write & ",
            "atelier git guard write | tee log",
            "atelier git guard write 2>/dev/null",
            "atelier git guard write # note",
            "atelier git guard write\ntrue",
            "atelier git guard write --default-branch $(git branch)",
            "atelier git guard write --default-branch \"`id`\"",
            "atelier git guard write --project-dir \"unclosed",
            "atelier git guard write *",
            "atelier git guard writer",
            "atelier git guard --target write",
            "timeout 5 atelier git guard write",
            "X=1 atelier git guard write",
            "/opt/bin/atelier git guard write",
            &format!("{new} || true"),
            &format!("time {new}"),
            &new.replace("exit 2", "exit 0"),
            &new.replace("막았습니다", "'; id; '"),
            &new.replace("--project-dir", "; --project-dir"),
            "\"$HOME\"/.local/bin/atelier git guard write",
        ] {
            assert_eq!(GuardCommand::parse(command), None, "{command}");
            assert!(mentions_guard(command), "{command}");
        }
    }

    #[test]
    fn a_default_branch_is_atelier_s_own_argument_in_every_spelling() {
        for args in [
            "--default-branch main",
            "--default-branch=main",
            "--default-branch 'main'",
            "--default-branch",
        ] {
            let command = parse(&format!("atelier git guard write {args}"));
            assert!(command.has_only_own_args(), "{args}");
            let more = parse(&format!("atelier git guard write {args} --opaque-exec ask"));
            assert!(!more.has_only_own_args(), "{args}");
        }
    }
}
