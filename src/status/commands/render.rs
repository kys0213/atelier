use crate::shared::text::{escape_unprintable, is_unprintable, shell_quote};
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

fn describe(reason: &UnverifiedReason) -> String {
    match reason {
        UnverifiedReason::List(error) => error.to_string(),
        UnverifiedReason::UnrecognizedOutput => {
            "`claude plugin list --json` 의 출력을 해석할 수 없습니다".to_string()
        }
        UnverifiedReason::UnreadableVersion(version) => {
            format!("설치된 플러그인의 버전 {version:?} 을 읽을 수 없습니다")
        }
    }
}
