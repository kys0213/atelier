mod status_fake_claude;

use predicates::prelude::*;
use predicates::str::contains;
use serde_json::{json, Value};
use status_fake_claude::fake_command::{add_command, add_node_script, write_executable};
use status_fake_claude::FakeClaude;
use std::time::{Duration, Instant};

const UPDATE: &str = "claude plugin update atelier@kys-claude-plugin --scope";

fn plugin(version: &str, scope: &str) -> Value {
    json!({
        "id": "atelier@kys-claude-plugin",
        "version": version,
        "scope": scope,
    })
}

fn report(fake: &FakeClaude) -> assert_cmd::assert::Assert {
    fake.atelier()
        .arg("status")
        .assert()
        .success()
        .stderr("")
        .stdout(contains("현재 폴더").not())
}

fn plugin_in(version: &str, scope: &str, path: &str) -> Value {
    let mut plugin = plugin(version, scope);
    plugin["projectPath"] = json!(path);
    plugin
}

fn listing(plugins: Value) -> FakeClaude {
    FakeClaude::printing(&plugins.to_string())
}

fn assert_unverified(fake: &FakeClaude, reason: &str) {
    report(fake)
        .stdout(contains("확인하지 못했습니다"))
        .stdout(contains(reason))
        .stdout(contains("설치되어 있지 않습니다").not());
}

#[test]
fn an_old_plugin_is_reported_with_the_way_out_in_order() {
    let output = report(&listing(json!([plugin("0.68.0", "user")])))
        .stdout(contains("0.68.0 (scope: user)"))
        .stdout(contains(
            "/atelier:setup, /atelier:update, /atelier:code-style",
        ))
        .stdout(contains("프로젝트 폴더에서").not())
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(output).unwrap();
    let update = text.find(&format!("{UPDATE} user\n")).unwrap();
    let install = text.find("최신 atelier 를 설치하세요").unwrap();
    assert!(update < install);
}

#[test]
fn the_skills_are_offered_to_those_with_the_old_plugin_too() {
    let install = "atelier plugins install --agent claude-code";
    report(&listing(json!([]))).stdout(contains(format!("놓으려면: {install}")));
    for version in ["0.68.0", "0.68.3"] {
        report(&listing(json!([plugin(version, "user")])))
            .stdout(contains(format!("옛 플러그인에서 옮기려면: {install}")))
            .stdout(contains("꺼 두었으면 다시 켜세요"))
            .stdout(contains("claude plugin uninstall").not());
    }
}

#[test]
fn each_project_folder_gets_its_own_update_command() {
    report(&listing(json!([
        plugin("0.68.0", "user"),
        plugin_in("0.67.0", "project", "/work/a"),
        plugin_in("0.67.0", "project", "/work/b"),
        plugin_in("0.67.0", "local", "/work/b"),
        plugin_in("0.68.1", "project", "/work/current"),
    ])))
    .stdout(contains("0.68.0 (scope: user)"))
    .stdout(contains("0.67.0 (scope: project, 폴더: /work/a)"))
    .stdout(contains("0.67.0 (scope: local, 폴더: /work/b)"))
    .stdout(contains(format!("       {UPDATE} user\n")))
    .stdout(contains(format!("(cd '/work/a' && {UPDATE} project)\n")))
    .stdout(contains(format!("(cd '/work/b' && {UPDATE} project)\n")))
    .stdout(contains(format!("(cd '/work/b' && {UPDATE} local)\n")))
    .stdout(contains(UPDATE).count(4))
    .stdout(contains("/work/current").not())
    .stdout(contains("프로젝트 폴더에서").not());
}

#[test]
fn entries_sharing_a_scope_and_folder_share_one_update_command() {
    report(&listing(json!([
        plugin_in("0.68.0", "project", "/work/a"),
        plugin_in("0.67.0", "project", "/work/a"),
    ])))
    .stdout(contains("0.68.0 (scope: project"))
    .stdout(contains("0.67.0 (scope: project"))
    .stdout(contains(UPDATE).count(1));
}

#[test]
fn a_project_entry_without_a_folder_still_warns_and_says_where_to_run() {
    report(&listing(json!([plugin("0.68.0", "project")])))
        .stdout(contains("경고"))
        .stdout(contains("0.68.0 (scope: project)"))
        .stdout(contains("설치한 프로젝트 폴더에서 실행하세요"))
        .stdout(contains(format!("       {UPDATE} project\n")))
        .stdout(contains("(cd ").not());
}

#[test]
fn the_printed_command_runs_in_a_folder_with_shell_characters() {
    let fake = FakeClaude::recording();
    let dir = fake.create_dir("it's a $HOME `x` \"q\" \\ dir");
    let path = dir.to_str().unwrap();
    fake.set_output(&json!([plugin_in("0.68.0", "project", path)]).to_string());

    let output = report(&fake).get_output().stdout.clone();
    let text = String::from_utf8(output).unwrap();
    let command = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("(cd "))
        .unwrap();

    fake.shell(command).assert().success().stdout(format!(
        "{path}\nplugin|update|atelier@kys-claude-plugin|--scope|project|"
    ));
}

#[test]
fn a_path_with_terminal_control_characters_is_escaped_and_not_in_a_command() {
    for (control, shown) in [
        ("\u{1b}[2J", "\\u{1b}[2J"),
        ("\n", "\\u{a}"),
        ("\u{9b}", "\\u{9b}"),
        ("\u{202e}", "\\u{202e}"),
        ("\u{61c}", "\\u{61c}"),
    ] {
        let path = format!("/work/{control}x");
        report(&listing(json!([plugin_in("0.68.0", "project", &path)])))
            .stdout(contains(format!("폴더: /work/{shown}x)")))
            .stdout(contains(control.to_string() + "x").not())
            .stdout(contains("(cd ").not())
            .stdout(contains("설치한 프로젝트 폴더에서 실행하세요"));
    }
}

#[test]
fn a_current_plugin_is_reported_without_a_warning() {
    report(&listing(json!([plugin("0.68.1", "user")])))
        .stdout(contains("문제없습니다"))
        .stdout(contains(UPDATE).not());
}

#[test]
fn an_absent_plugin_is_reported_as_not_installed() {
    report(&listing(json!([])))
        .stdout(contains("설치되어 있지 않습니다"))
        .stdout(contains(UPDATE).not());
}

#[test]
fn an_old_plugin_at_the_end_of_a_large_list_is_found() {
    let mut plugins: Vec<Value> = (0..5000)
        .map(|n| json!({"id": format!("other-{n}@somewhere"), "version": "1.0.0"}))
        .collect();
    plugins.push(plugin("0.68.0", "user"));
    let list = json!(plugins);
    assert!(list.to_string().len() > 200_000);
    report(&listing(list)).stdout(contains("0.68.0 (scope: user)"));
}

#[test]
fn a_missing_claude_is_unverified() {
    assert_unverified(
        &FakeClaude::absent(),
        "PATH 에서 `claude` 를 찾지 못했습니다",
    );
}

#[test]
fn a_failing_claude_is_unverified() {
    assert_unverified(
        &FakeClaude::script("echo secret-detail >&2\nexit 7"),
        "종료 코드 7",
    );
}

#[test]
fn a_claude_whose_interpreter_is_missing_is_not_called_missing() {
    let fake = FakeClaude::absent();
    write_executable(&fake.program(), "#!/nonexistent/node\n");
    assert_unverified(&fake, "`claude` 를 찾았지만 실행하지 못했습니다");
    report(&fake)
        .stdout(contains("해석기"))
        .stdout(contains("찾지 못했습니다").not());
}

#[test]
fn a_claude_that_lacks_a_command_points_at_path_not_at_claude() {
    let fake = FakeClaude::absent();
    let elsewhere = fake.create_dir("elsewhere");
    add_command(&elsewhere.join("node"), "");
    add_node_script(&fake.program(), &elsewhere);
    assert_unverified(&fake, "종료 코드 127");
    report(&fake).stdout(contains("`claude` 에 필요한 명령(예: `node`)"));
}

#[test]
fn unknown_output_is_unverified() {
    assert_unverified(
        &FakeClaude::printing("No plugins installed."),
        "출력을 해석할 수 없습니다",
    );
}

#[test]
fn an_unreadable_version_is_shown_with_control_characters_escaped() {
    let fake = listing(json!([plugin("\u{1b}[31mlatest", "user")]));
    assert_unverified(&fake, "latest");
    report(&fake).stdout(contains("\u{1b}").not());
}

#[test]
fn a_hanging_claude_is_unverified_after_five_seconds() {
    let fake = FakeClaude::script("exec /bin/sleep 30");
    let started = Instant::now();
    assert_unverified(&fake, "5초");
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_secs(5), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
}

#[test]
fn unknown_arguments_are_a_usage_error() {
    for argument in ["--json", "extra"] {
        FakeClaude::absent()
            .atelier()
            .args(["status", argument])
            .assert()
            .code(2)
            .stdout("");
    }
}

#[test]
fn the_help_tells_what_status_shows_and_its_exit_codes() {
    let help = |args: &[&str]| {
        let run = FakeClaude::absent().atelier().args(args).assert();
        let help = String::from_utf8(run.success().get_output().stdout.clone()).unwrap();
        help.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let shows = "Show the CLI version, the automations in Orca, what is installed for coding agents, and whether an old atelier plugin can overwrite this CLI";
    assert!(help(&["--help"]).contains(shows));
    let own = help(&["status", "--help"]);
    for part in [
        shows,
        "exit 0: shown, also when something is left for you or could not be read",
        "1: the report could not be written",
        "2: usage",
    ] {
        assert!(own.contains(part), "no {part:?} in {own}");
    }
}

const NOT_FOUND: &str = "PATH 에서 `claude` 를 찾지 못했습니다";
const NO_ABSOLUTE_ENTRY: &str = "PATH 에 절대 경로 항목이 없어";
const RELATIVE_PATHS: [&str; 5] = ["", ".", ":/nonexistent", "/nonexistent:", "bin"];

fn plant_in_the_current_folder(fake: &FakeClaude, name: &str) {
    let work = fake.dir("work");
    std::fs::create_dir(work.join("bin")).unwrap();
    for program in [work.join(name), work.join("bin").join(name)] {
        add_command(&program, &format!(": > \"${{0%{name}}}ran\"\nprintf '[]'"));
    }
}

fn planted_program_ran(fake: &FakeClaude) -> bool {
    let work = fake.dir("work");
    work.join("ran").exists() || work.join("bin/ran").exists()
}

#[test]
fn a_claude_reached_through_a_relative_path_entry_is_not_run() {
    let fake = FakeClaude::absent();
    plant_in_the_current_folder(&fake, "claude");
    for path in RELATIVE_PATHS {
        let reason = match path.contains("/nonexistent") {
            true => NOT_FOUND,
            false => NO_ABSOLUTE_ENTRY,
        };
        fake.atelier()
            .env("PATH", path)
            .arg("status")
            .assert()
            .success()
            .stdout(contains(reason));
        assert!(!planted_program_ran(&fake), "PATH={path:?}");
    }
}

#[test]
fn an_absolute_entry_after_a_relative_one_is_used() {
    let fake = listing(json!([plugin("0.68.0", "user")]));
    plant_in_the_current_folder(&fake, "claude");
    for path in RELATIVE_PATHS {
        let path = format!("{path}:{}", fake.dir("bin").display());
        fake.atelier()
            .env("PATH", &path)
            .arg("status")
            .assert()
            .success()
            .stdout(contains("0.68.0 (scope: user)"));
        assert!(!planted_program_ran(&fake), "PATH={path:?}");
    }
}

#[test]
fn an_unset_path_finds_no_claude() {
    FakeClaude::absent()
        .atelier()
        .env_remove("PATH")
        .arg("status")
        .assert()
        .success()
        .stdout(contains(NOT_FOUND));
}

#[test]
fn a_claude_script_does_not_get_its_interpreter_from_the_current_folder() {
    let fake = FakeClaude::absent();
    fake.set_output(&json!([plugin("0.68.0", "user")]).to_string());
    add_command(&fake.dir("bin/node"), "exec /bin/cat \"${0%/*}/../output\"");
    add_node_script(&fake.program(), &fake.dir("bin"));
    plant_in_the_current_folder(&fake, "node");
    for path in RELATIVE_PATHS {
        let path = format!("{path}:{}", fake.dir("bin").display());
        let output = fake.atelier().env("PATH", &path).arg("status").output();
        assert!(!planted_program_ran(&fake), "PATH={path:?}");
        let text = String::from_utf8(output.unwrap().stdout).unwrap();
        assert!(text.contains("0.68.0 (scope: user)"), "{text}");
    }
}
