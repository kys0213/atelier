use crate::status::core::claude_cli::ListError;
use crate::status::core::old_plugin::{
    InstalledPlugin, OldPluginStatus, UnverifiedReason, MINIMUM_VERSION, PLUGIN_ID,
};

pub fn render(status: &OldPluginStatus) -> String {
    let body = match status {
        OldPluginStatus::NotInstalled => "  설치되어 있지 않습니다.\n".to_string(),
        OldPluginStatus::UpToDate => {
            format!("  문제없습니다. {MINIMUM_VERSION} 보다 낮은 버전이 없습니다.\n")
        }
        OldPluginStatus::Outdated(plugins) => render_outdated(plugins),
        OldPluginStatus::Unverified(reason) => format!(
            "  확인하지 못했습니다: {}.\n  \
             옛 플러그인이 없다는 뜻이 아닙니다. 플러그인을 쓰고 있다면 {MINIMUM_VERSION} 이상으로 \
             갱신한 뒤 최신 atelier 를 설치하세요.\n",
            describe(reason)
        ),
    };
    format!("옛 플러그인 {PLUGIN_ID}\n{body}")
}

fn render_outdated(plugins: &[InstalledPlugin]) -> String {
    let mut out = format!(
        "  경고: {MINIMUM_VERSION} 보다 낮은 버전이 있습니다. 새 atelier CLI 를 옛 버전으로 덮어쓸 수 있습니다.\n"
    );
    let mut commands = Vec::new();
    let mut commands_without_folder = Vec::new();
    for plugin in plugins {
        let scope = plugin.scope.as_str();
        let folder = match &plugin.project_path {
            Some(path) => format!(", 폴더: {}", escape_unprintable(path)),
            None => String::new(),
        };
        out.push_str(&format!(
            "    - {} (scope: {scope}{folder})\n",
            plugin.version
        ));

        let update = format!("claude plugin update {PLUGIN_ID} --scope {scope}");
        match &plugin.project_path {
            Some(path) if !path.contains(is_unprintable) => push_unique(
                &mut commands,
                format!("(cd {} && {update})", shell_quote(path)),
            ),
            None if !plugin.scope.is_folder_bound() => push_unique(&mut commands, update),
            _ => push_unique(&mut commands_without_folder, update),
        }
    }

    out.push_str(&format!(
        "\n  갱신하기 전에는 /atelier:setup, /atelier:update, /atelier:code-style 을 실행하지 마세요.\n\n  \
         1. 플러그인을 {MINIMUM_VERSION} 이상으로 갱신하고 Claude Code 를 다시 시작하세요.\n"
    ));
    for command in &commands {
        out.push_str(&format!("       {command}\n"));
    }
    if !commands_without_folder.is_empty() {
        out.push_str("     다음 명령은 플러그인을 설치한 프로젝트 폴더에서 실행하세요.\n");
    }
    for command in &commands_without_folder {
        out.push_str(&format!("       {command}\n"));
    }
    out.push_str(
        "  2. 갱신한 뒤 최신 atelier 를 설치하세요.\n  \
         3. `atelier status` 로 다시 확인하세요.\n",
    );
    out
}

fn push_unique(commands: &mut Vec<String>, command: String) {
    if !commands.contains(&command) {
        commands.push(command);
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Control characters, plus the line separators and bidirectional marks that
/// make a terminal show text in another order.
fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn escape_unprintable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if is_unprintable(c) {
                c.escape_unicode().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn describe(reason: &UnverifiedReason) -> String {
    match reason {
        UnverifiedReason::List(ListError::NoAbsolutePathEntry) => {
            "PATH 에 절대 경로 항목이 없어 `claude` 를 찾을 수 없습니다".to_string()
        }
        UnverifiedReason::List(ListError::ClaudeNotFound) => {
            "PATH 에서 `claude` 를 찾지 못했습니다".to_string()
        }
        UnverifiedReason::List(ListError::InterpreterNotFound) => {
            "`claude` 를 찾았지만 실행하지 못했습니다. 파일의 첫 줄에 적힌 해석기가 없습니다".to_string()
        }
        // The shell and `env` exit with 127 when they cannot find a command.
        UnverifiedReason::List(ListError::Failed(Some(127))) => {
            "`claude plugin list --json` 이 종료 코드 127 로 실패했습니다. `claude` 에 필요한 명령(예: `node`)이 \
             PATH 의 절대 경로 항목에 없을 수 있습니다"
                .to_string()
        }
        UnverifiedReason::List(ListError::Failed(Some(code))) => {
            format!("`claude plugin list --json` 이 종료 코드 {code} 로 실패했습니다")
        }
        UnverifiedReason::List(ListError::Failed(None)) => {
            "`claude plugin list --json` 이 신호를 받아 중단됐습니다".to_string()
        }
        UnverifiedReason::List(ListError::TimedOut(limit)) => format!(
            "`claude plugin list --json` 이 {}초 안에 끝나지 않았습니다",
            limit.as_secs_f32()
        ),
        UnverifiedReason::List(ListError::TooMuchOutput(limit)) => format!(
            "`claude plugin list --json` 의 출력이 {} MiB 를 넘어 읽기를 멈췄습니다",
            limit / (1024 * 1024)
        ),
        UnverifiedReason::List(ListError::Io(detail)) => {
            format!("`claude plugin list --json` 을 실행하지 못했습니다 ({detail})")
        }
        UnverifiedReason::UnrecognizedOutput => {
            "`claude plugin list --json` 의 출력을 해석할 수 없습니다".to_string()
        }
        UnverifiedReason::UnreadableVersion(version) => {
            format!("설치된 플러그인의 버전 {version:?} 을 읽을 수 없습니다")
        }
    }
}
