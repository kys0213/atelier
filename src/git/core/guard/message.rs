use super::Action;
use crate::git::core::bash_classifier::{BypassHit, BypassRule};
use crate::git::core::git::{GitFailure, Refusal, RefusalCause};
use crate::git::core::repo_layout::{Closed, Denial};
use crate::git::types::{DefaultBranchSource, ProtectionRule};
use crate::shared::access::user_id;
use crate::shared::agent::Agent;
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
    agent: Agent,
    subject: &str,
    asked_in: &str,
    failure: &GitFailure,
) -> String {
    let (short, name) = (agent.short_name(), agent.name());
    let lines = match failure {
        GitFailure::NotRun(why) => vec![
            format!("[atelier guard] git 을 실행하지 못해 브랜치를 확인할 수 없어서 막았습니다 — {subject}"),
            format!("- 이유: {why}"),
            format!("- 저장소: {asked_in}"),
            format!("복구: {short} 밖의 터미널에서 이 저장소로 가서 `git status` 를 실행해 보세요. 거기서 되면 {name} 를 그 터미널에서 다시 시작하세요. guard 는 PATH 의 절대 경로 항목에서만 git 을 찾습니다."),
        ],
        GitFailure::BadUsage { error, version } => vec![
            format!("[atelier guard] git 이 guard 의 명령을 받아들이지 않아 브랜치를 확인할 수 없어서 막았습니다 — {subject}"),
            format!("- git 오류: {error}"),
            format!("- git 버전: {}", version.as_deref().unwrap_or("확인하지 못했습니다")),
            format!("- 저장소: {asked_in}"),
            usage_recovery(agent, version.as_deref()),
        ],
        GitFailure::Refused(refusal) => {
            let mut lines = vec![
                format!("[atelier guard] git 이 저장소를 읽지 못해 브랜치를 확인할 수 없어서 막았습니다 — {subject}"),
                format!("- git 오류: {}", main_error(&refusal.error)),
                format!("- 저장소: {}", refusal.repository.display()),
            ];
            lines.extend(recovery(agent, refusal));
            lines
        }
    };
    closing(agent, lines)
}

/// For an input that does not tell what the call changes.
pub(in crate::git) fn unreadable_reason(agent: Agent, why: &str) -> String {
    let (short, name) = (agent.short_name(), agent.name());
    closing(
        agent,
        vec![
            format!("[atelier guard] {name} 가 넘긴 입력을 읽지 못해 검사할 수 없어서 막았습니다."),
            format!("- 이유: {why}"),
            format!("복구: {short} 밖의 터미널에서 atelier 를 최신 버전으로 올리세요. 그래도 막히면 guard 를 끄세요."),
        ],
    )
}

pub(super) fn remote_reason(agent: Agent, subject: &str) -> String {
    closing(
        agent,
        vec![
            format!("[atelier guard] 원격 환경에 있는 저장소의 브랜치는 확인할 수 없어서 막았습니다 — {subject}"),
            "복구: 바꿔도 되는 브랜치면 사용자가 그 환경에서 직접 바꾸세요.".to_string(),
        ],
    )
}

fn closing(agent: Agent, mut lines: Vec<String>) -> String {
    lines.push(format!("guard 를 끄려면: {}", way_off(agent)));
    lines
        .iter()
        .map(|line| line.replace(char::is_control, "?"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn way_off(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "편집기로 ~/.claude/settings.json(CLAUDE_CONFIG_DIR 를 쓰면 그 폴더의 settings.json)과 이 저장소의 .claude/settings.json 을 열어 hooks.PreToolUse 에서 `atelier git guard` 가 든 항목을 지우세요.",
        Agent::Codex => "터미널에서 `atelier plugins install --agent codex --without guard` 를 실행하세요.",
    }
}

/// The first git with `branch --show-current`.
const OLDEST_GIT: (u32, u32) = (2, 22);

fn usage_recovery(agent: Agent, version: Option<&str>) -> String {
    let (short, name) = (agent.short_name(), agent.name());
    let (major, minor) = OLDEST_GIT;
    match version.and_then(major_and_minor) {
        Some(found) if found < OLDEST_GIT => format!(
            "복구: 이 git 은 guard 에 필요한 버전보다 낮습니다. git 을 {major}.{minor} 이상으로 올리세요. git 이 여러 개 설치돼 있으면 PATH 에서 새 git 이 먼저 나오게 하고 {name} 를 다시 시작하세요."
        ),
        _ => format!(
            "복구: guard 에는 git {major}.{minor} 이상이 필요합니다. {short} 밖의 터미널에서 `git --version` 으로 버전을 확인하고, `git branch --show-current` 가 되는지 보세요."
        ),
    }
}

fn major_and_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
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

const NO_COMMAND: &str = "이름에 특수 문자가 있어 명령을 만들지 않았습니다.";
const TRUSTED_CODE_RUNS: &str = "그러면 이 저장소의 git 설정과 hook 이 실행될 수 있습니다";
const KEEP_WORK: &str =
    "push 하지 않은 작업이 들어 있을 수 있으니 저장소를 지우거나 다시 받지 마세요.";

/// An error with an unknown wording gets the general advice.
fn recovery(agent: Agent, refusal: &Refusal) -> Vec<String> {
    let (short, name) = (agent.short_name(), agent.name());
    let error = &refusal.error;
    let shown = refusal.repository.display();
    if error.contains("dubious ownership") {
        let trust = format!("복구: 이 폴더의 소유자가 git 을 실행한 사용자와 다릅니다. 폴더를 믿을 수 있으면 사용자가 {short} 밖의 터미널에서(컨테이너면 그 안에서) 이 폴더 하나만 등록하세요");
        return match safe_directory_command(&refusal.repository) {
            Some(command) => vec![
                format!("{trust}. {TRUSTED_CODE_RUNS}:"),
                format!("  {command}"),
            ],
            None => vec![format!(
                "{trust}. {TRUSTED_CODE_RUNS}. {NO_COMMAND} 폴더의 소유자나 이름을 바꾸세요."
            )],
        };
    }
    match &refusal.cause {
        RefusalCause::Closed(closed) => return closed_recovery(agent, closed),
        RefusalCause::OriginHead(broken) => {
            if let Some(real) = &broken.led_to {
                return vec![format!("복구: 원격의 브랜치 정보를 받아 적은 파일이 손상됐습니다({}). {} git 이 만든 파일이 맞을 때만 그 저장소에서 지우세요.", real.display(), led_to_warning(real))];
            }
            let mut lines = with_command(
                format!("복구: 원격의 브랜치 정보를 받아 적은 파일이 손상됐습니다({}). 내가 만든 커밋이나 브랜치는 이 파일에 없습니다. {short} 밖의 터미널에서 이 파일만 지우세요", broken.file.display()),
                quoted(&broken.file).map(|file| format!("rm {file}")),
            );
            lines.push("지운 다음 이 저장소에서 `git fetch origin` 과 `git remote set-head origin --auto` 를 실행하면 원격에서 다시 받아 적습니다. 그때까지 guard 는 기본 브랜치를 main·develop·master 에서만 찾습니다.".to_string());
            return lines;
        }
        RefusalCause::GitDirVariable(value) if error.contains("not a git repository") => {
            return vec![format!("복구: 환경 변수 GIT_DIR 이 가리키는 곳이 저장소가 아니거나 읽을 수 없습니다(지금 값: `GIT_DIR={value}`). {short} 밖의 터미널에서 `unset GIT_DIR` 를 실행하고 {name} 를 그 터미널에서 다시 시작하세요. 셸 설정이나 {short} 설정 파일의 env 에 GIT_DIR 가 있으면 거기서도 지우세요.")]
        }
        RefusalCause::GitDirVariable(_) | RefusalCause::Unknown => {}
    }
    vec![
        if DANGLING_GITFILE.iter().any(|said| error.contains(said)) {
            format!("복구: {shown}/.git 이 가리키는 폴더가 없거나 손상됐습니다. 원래 저장소를 옮겼으면 {short} 밖의 터미널에서 그 저장소로 가서 `git worktree repair <이 폴더>` 를 실행하세요. 옮기지 않았으면 {KEEP_WORK} 먼저 두 폴더를 통째로 다른 곳에 복사하세요.")
        } else if error.contains("not a git repository (") {
            format!("복구: {shown} 의 git 폴더가 손상돼서 git 이 저장소로 보지 않습니다. {KEEP_WORK} 먼저 이 폴더를 `.git` 까지 통째로 다른 곳에 복사하세요. 그다음 백업이나 원격에서 다른 폴더로 다시 받으세요. 저장소로 쓴 적이 없는 폴더면 복사한 뒤 `.git` 의 이름을 바꾸세요.")
        } else if error.contains("config") {
            format!("복구: 오류에 나온 git 설정 파일을 편집기로 고치세요. `.git/config` 처럼 상대 경로면 {shown} 안의 파일입니다.")
        } else {
            format!("복구: {short} 밖의 터미널에서 {shown} 로 가서 `git status` 를 실행하고 오류를 고치세요.")
        },
    ]
}

fn closed_recovery(agent: Agent, closed: &Closed) -> Vec<String> {
    let (short, name) = (agent.short_name(), agent.name());
    let path = closed.path.display();
    let problem =
        format!("복구: {path} 에 접근할 권한이 없어서 git 이 저장소를 열지 못합니다. {KEEP_WORK}");
    if let Some(real) = &closed.led_to {
        return vec![format!(
            "{problem} {} 아는 저장소면 그 폴더의 소유자와 권한을 고치세요.",
            led_to_warning(real)
        )];
    }
    let target = quoted(closed.git_dir.as_deref().unwrap_or(&closed.path));
    match (closed.denial, &closed.git_dir) {
        (Denial::Mode, git_dir) => with_command(
            format!("{problem} {short} 밖의 터미널에서 권한을 고치세요"),
            target.map(|target| match git_dir {
                Some(_) => format!("chmod -R u+rwX {target}"),
                None => format!("chmod u+rwX {target}"),
            }),
        ),
        (Denial::OtherOwner, Some(_)) => with_command(
            format!("{problem} 소유자가 지금 사용자와 다릅니다. sudo 나 컨테이너로 git 을 실행하면 이렇게 됩니다. 폴더를 믿을 수 있으면 {short} 밖의 터미널에서 소유자를 지금 사용자로 바꾸세요. 컨테이너면 그 안에서 root 로 `sudo` 를 빼고 실행하세요. {TRUSTED_CODE_RUNS}"),
            target.map(|target| format!("sudo chown -R {} {target}", user_id())),
        ),
        (Denial::OtherOwner, None) => vec![format!("{problem} 소유자가 지금 사용자와 다릅니다. 그 소유자에게 권한을 받거나, 그 소유자로 {name} 를 실행하세요.")],
        (Denial::Other, _) => vec![format!("{problem} 소유자와 기본 권한은 맞습니다. {short} 밖의 터미널에서 `ls -ld` 로 이 경로의 접근 제어 목록(ACL)을 확인하세요. macOS 면 시스템 설정의 개인정보 보호에서 터미널이 이 폴더를 읽을 수 있는지도 확인하세요.")],
    }
}

fn led_to_warning(real: &Path) -> String {
    format!("이 저장소의 git 정보는 {} 로 이어집니다. 연 폴더의 내용이 정한 경로라서 명령을 만들지 않았습니다. 내 원래 저장소가 맞는지 먼저 확인하세요. 모르는 경로면 바꾸거나 지우지 마세요.", real.display())
}

/// `advice` with the command to paste on its own line.
fn with_command(advice: String, command: Option<String>) -> Vec<String> {
    match command {
        Some(command) => vec![format!("{advice}:"), format!("  {command}")],
        None => vec![format!("{advice}. {NO_COMMAND}")],
    }
}

/// A shell word, or `None` for a name that a terminal does not show as it is.
fn quoted(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    (!path.contains(is_misleading)).then(|| format!("'{}'", path.replace('\'', r"'\''")))
}

/// Characters that move the text around them or that nobody sees.
fn is_misleading(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
        || matches!(
            c,
            '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        )
}

/// `None` when no single quoted line registers this folder alone: git reads a
/// trailing `/*` as every folder below.
fn safe_directory_command(folder: &Path) -> Option<String> {
    quoted(folder)
        .filter(|_| !folder.ends_with("*"))
        .map(|folder| format!("git config --global --add safe.directory {folder}"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::core::repo_layout::BrokenRef;
    use std::path::PathBuf;

    #[test]
    fn only_a_closed_folder_in_the_repository_gets_a_command() {
        let recovery = |denial, outside: Option<&str>| {
            closed_recovery(
                Agent::ClaudeCode,
                &Closed {
                    path: PathBuf::from("/repo/.git"),
                    git_dir: Some(PathBuf::from("/repo/.git")),
                    led_to: outside.map(PathBuf::from),
                    denial,
                },
            )
        };
        let chown = format!("  sudo chown -R {} '/repo/.git'", user_id());
        let chmod = "  chmod -R u+rwX '/repo/.git'".to_string();
        for (denial, command) in [
            (Denial::OtherOwner, Some(chown)),
            (Denial::Mode, Some(chmod)),
            (Denial::Other, None),
        ] {
            assert_eq!(recovery(denial, None).get(1), command.as_ref());
            let outside = recovery(denial, Some("/var/root"));
            assert_eq!(outside.len(), 1);
            assert!(outside[0].contains("/var/root"));
            assert!(!outside[0].contains("chown") && !outside[0].contains("chmod"));
        }
    }
    fn closed_by_another_owner(git_dir: &str) -> Vec<String> {
        closed_recovery(
            Agent::ClaudeCode,
            &Closed {
                path: PathBuf::from(git_dir),
                git_dir: Some(PathBuf::from(git_dir)),
                led_to: None,
                denial: Denial::OtherOwner,
            },
        )
    }

    fn broken_ref(file: &str) -> Vec<String> {
        recovery(
            Agent::ClaudeCode,
            &Refusal {
                error: "fatal: No such ref: refs/remotes/origin/HEAD".to_string(),
                repository: PathBuf::from("/repo"),
                cause: RefusalCause::OriginHead(BrokenRef {
                    file: PathBuf::from(file),
                    led_to: None,
                }),
            },
        )
    }

    #[test]
    fn a_name_the_shell_would_read_is_quoted_in_every_command() {
        for (name, word) in [
            ("a b", "'/r/a b'"),
            ("it's", r"'/r/it'\''s'"),
            ("$(id)`id`;id&", "'/r/$(id)`id`;id&'"),
            ("-rf \"x\"", "'/r/-rf \"x\"'"),
            ("한글", "'/r/한글'"),
        ] {
            let path = format!("/r/{name}");
            let chown = format!("  sudo chown -R {} {word}", user_id());
            assert_eq!(closed_by_another_owner(&path)[1], chown);
            assert_eq!(broken_ref(&path)[1], format!("  rm {word}"));
            let register = format!("git config --global --add safe.directory {word}");
            assert_eq!(safe_directory_command(Path::new(&path)), Some(register));
        }
    }

    #[test]
    fn a_name_that_looks_different_on_the_screen_gets_no_command() {
        let hidden = "\n\r\t\u{1b}\u{7f}\u{85}\u{61c}\u{200b}\u{200c}\u{200d}\u{200e}\u{200f}\
                      \u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2060}\
                      \u{2066}\u{2067}\u{2068}\u{2069}\u{feff}\
                      \u{ad}\u{2028}\u{2029}\u{3164}\u{ffa0}";
        for hidden in hidden.chars() {
            let path = format!("/r/a{hidden}b");
            for lines in [closed_by_another_owner(&path), broken_ref(&path)] {
                assert!(lines[0].contains(NO_COMMAND), "{hidden:?}");
                assert!(
                    lines.iter().all(|line| !line.starts_with("  ")),
                    "{hidden:?}: {lines:?}"
                );
            }
            assert_eq!(safe_directory_command(Path::new(&path)), None);
        }
    }

    #[test]
    fn trusting_a_folder_warns_that_its_hooks_may_run() {
        let dubious = recovery(
            Agent::ClaudeCode,
            &Refusal {
                error: "fatal: detected dubious ownership in repository at '/repo'".to_string(),
                repository: PathBuf::from("/repo"),
                cause: RefusalCause::Unknown,
            },
        );
        for lines in [dubious, closed_by_another_owner("/repo/.git")] {
            assert!(
                lines[0].contains("git 설정과 hook 이 실행될 수 있습니다"),
                "{lines:?}"
            );
        }
    }
}
