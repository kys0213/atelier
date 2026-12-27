use super::Action;
use crate::git::core::bash_classifier::{BypassHit, BypassRule};
use crate::git::core::git::GitFailure;
use crate::git::types::{DefaultBranchSource, ProtectionRule};
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) enum Notice {
    None,
    OpaqueAsk,
    OpaqueBlocked,
}

pub(super) struct BranchReport<'a> {
    pub(super) branch: &'a str,
    pub(super) rule: ProtectionRule,
    pub(super) root: &'a str,
    pub(super) project_dir: &'a str,
    pub(super) cwd: Option<&'a str>,
    pub(super) action: Action,
    pub(super) subject: &'a str,
    pub(super) script: &'a str,
    pub(super) notice: Notice,
}

fn rule_label(rule: ProtectionRule, branch: &str) -> String {
    match rule {
        ProtectionRule::DefaultBranch {
            source: DefaultBranchSource::Pinned,
        } => format!("기본 브랜치 보호(--default-branch {branch})"),
        ProtectionRule::DefaultBranch {
            source: DefaultBranchSource::Detected,
        } => format!("기본 브랜치 보호(자동 감지: {branch})"),
        ProtectionRule::Develop => "develop 고정 보호".to_string(),
        ProtectionRule::Extra => "추가 보호(--protected-branches)".to_string(),
    }
}

/// The one Branch Guard message, shared by the write tool and Bash.
pub(super) fn render_branch_report(r: &BranchReport) -> String {
    let what = match r.action {
        Action::Commit => "커밋하려 합니다",
        Action::Modify => "파일을 수정하려 합니다",
        Action::MaybeModify => "파일을 수정할 수 있는 명령을 실행하려 합니다",
    };
    let location = match r.cwd {
        Some(cwd) => format!("프로젝트: {}, 명령 cwd: {cwd}", r.project_dir),
        None => format!("프로젝트: {}", r.project_dir),
    };
    let mut lines = vec![
        format!(
            "[Branch Guard] 보호 브랜치({})에서 {what} — {}",
            r.branch, r.subject
        ),
        format!(
            "- 현재 브랜치: {} / 대상 저장소: {} ({location})",
            r.branch, r.root
        ),
        format!("- 발동 규칙: {}", rule_label(r.rule, r.branch)),
    ];
    match r.notice {
        Notice::None => {}
        Notice::OpaqueAsk => lines.push(
            "스크립트/대상 내부를 확인할 수 없어 확인을 요청합니다. 저장소 파일을 바꾸지 않는다면 승인하세요."
                .to_string(),
        ),
        Notice::OpaqueBlocked => lines.push(
            "스크립트/대상 내부를 확인할 수 없어 차단합니다. 저장소 파일을 바꾸지 않는 조회라면 인터프리터·스크립트 없이(`ls`·`cat`·`grep` 등) 다시 시도하세요."
                .to_string(),
        ),
    }
    lines.push(format!(
        "가드 오작동을 의심하기 전에 `git -C {} branch --show-current` 로 브랜치를 먼저 확인하세요.",
        r.root
    ));
    lines.push("해소: 새 브랜치를 만든 뒤 다시 시도하세요:".to_string());
    lines.push(format!("  {} <branch-name>", r.script));
    lines.join("\n")
}

/// `asked_in` is where git was asked.
pub(in crate::git::core) fn git_failure_reason(
    subject: &str,
    asked_in: &str,
    failure: &GitFailure,
) -> String {
    let mut lines = match failure {
        GitFailure::NotRun(why) => vec![
            format!("[atelier guard] git 을 실행하지 못해 브랜치를 확인할 수 없어서 막았습니다 — {subject}"),
            format!("- 이유: {why}"),
            format!("- 저장소: {asked_in}"),
            "복구: Claude 밖의 터미널에서 이 저장소로 가서 `git status` 를 실행해 보세요. 거기서 되면 Claude Code 를 그 터미널에서 다시 시작하세요. guard 는 PATH 의 절대 경로 항목에서만 git 을 찾습니다.".to_string(),
        ],
        GitFailure::Refused { error, repository } => {
            let mut lines = vec![
                format!("[atelier guard] git 이 저장소를 읽지 못해 브랜치를 확인할 수 없어서 막았습니다 — {subject}"),
                format!("- git 오류: {}", main_error(error)),
                format!("- 저장소: {}", repository.display()),
            ];
            lines.extend(recovery(error, repository));
            lines
        }
    };
    lines.push("guard 를 끄려면: 편집기로 ~/.claude/settings.json(CLAUDE_CONFIG_DIR 를 쓰면 그 폴더의 settings.json)과 이 저장소의 .claude/settings.json 을 열어 hooks.PreToolUse 에서 `atelier git guard` 가 든 항목을 지우세요.".to_string());
    lines
        .iter()
        .map(|line| line.replace(char::is_control, "?"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Without git's own advice, which can follow the error on more lines.
fn main_error(stderr: &str) -> String {
    match stderr.lines().find(|line| line.starts_with("fatal: ")) {
        Some(fatal) => fatal.to_string(),
        None => stderr.lines().collect::<Vec<_>>().join(" / "),
    }
}

/// How git says that a `.git` file leads nowhere. Newer versions use the second.
const DANGLING_GITFILE: [&str; 2] = [
    "not a git repository: ",
    "gitfile does not point to a valid repository: ",
];

/// An error with an unknown wording gets the general advice.
fn recovery(error: &str, repository: &Path) -> Vec<String> {
    let shown = repository.display();
    if error.contains("dubious ownership") {
        let trust = "복구: 이 폴더의 소유자가 git 을 실행한 사용자와 다릅니다. 폴더를 믿을 수 있으면 사용자가 Claude 밖의 터미널에서(컨테이너면 그 안에서) 이 폴더 하나만 등록하세요. 등록하면 이 저장소의 git 설정과 hook 이 실행될 수 있습니다";
        return match safe_directory_command(repository) {
            Some(command) => vec![format!("{trust}:"), format!("  {command}")],
            None => vec![format!("{trust}. 폴더 이름에 특수 문자가 있어 명령을 만들지 않았습니다. 폴더의 소유자나 이름을 바꾸세요.")],
        };
    }
    vec![
        if DANGLING_GITFILE.iter().any(|said| error.contains(said)) {
            format!("복구: {shown}/.git 이 가리키는 폴더가 없습니다. 원래 저장소를 옮겼으면 Claude 밖의 터미널에서 그 저장소로 가서 `git worktree repair <이 폴더>` 를 실행하세요.")
        } else if error.contains("not a git repository (") {
            format!("복구: {shown}/.git 이 있지만 손상돼서 git 이 저장소로 보지 않습니다. 백업이나 원격에서 다시 받으세요. 저장소가 아니면 이 `.git` 을 지우세요.")
        } else if error.contains("config") {
            format!("복구: 오류에 나온 git 설정 파일을 편집기로 고치세요. `.git/config` 처럼 상대 경로면 {shown} 안의 파일입니다.")
        } else {
            format!("복구: Claude 밖의 터미널에서 {shown} 로 가서 `git status` 를 실행하고 오류를 고치세요.")
        },
    ]
}

/// `None` when no single quoted line registers this folder alone: git reads a
/// trailing `/*` as every folder below.
fn safe_directory_command(folder: &Path) -> Option<String> {
    let path = folder.to_str()?;
    let plain = !path.contains(char::is_control) && !path.ends_with("/*");
    plain.then(|| {
        let quoted = path.replace('\'', r"'\''");
        format!("git config --global --add safe.directory '{quoted}'")
    })
}

pub(super) fn bypass_reason(hit: &BypassHit) -> String {
    let rule = match hit.rule {
        BypassRule::NoVerifyFlag => "--no-verify",
        BypassRule::CommitShortNoVerify => "commit -n",
        BypassRule::HooksPathConfig => "core.hooksPath",
        BypassRule::HooksPathEnv => "core.hooksPath env",
        BypassRule::HookSkipEnv => "hook skip env",
        BypassRule::HooksDirWrite => ".git/hooks 변경",
    };
    let detail = if rule == hit.token {
        rule.to_string()
    } else {
        format!("{rule}: {}", hit.token)
    };
    format!(
        "[Hook Guard] git hook 우회({detail})는 프로젝트 정책상 금지입니다(브랜치 무관). hook 실패 원인을 수정한 뒤 다시 실행하세요."
    )
}
