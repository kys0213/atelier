mod fake_command;
mod install_fake_release;
mod orca_inside;

use install_fake_release::*;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const ORDER: &str =
    "atelier 플러그인을 쓰고 있다면 0.68.1 이상으로 갱신한 뒤 최신 atelier 를 설치하세요.";
const CANNOT_CHECK: &str = "이 `gh` 로는 확인할 수 없습니다.";
const NO_GH: &str = "attestation 은 확인하지 않았습니다: `gh` 가 없습니다.";

fn gh(signed_in: bool, verified: bool) -> String {
    format!(
        "printf '%s\\n' \"$GH_HOST $*\" >>\"$root/gh.log\"\n\
         case \"$*\" in\n\
         'attestation verify --help') echo '--signer-workflow string' ;;\n\
         'auth status --hostname github.com') {signed_in} ;;\n\
         'attestation verify '*) echo gh-detail; {verified} ;;\n\
         *) exit 9 ;;\n\
         esac"
    )
}

#[test]
fn installs_the_latest_version_into_an_empty_home() {
    in_each_shell(|s| {
        s.publish_latest("1.2.3");

        let out = s.succeeds(&[]);

        out.shows("설치했습니다: atelier 1.2.3");
        out.shows(NO_GH);
        out.shows("status of 1.2.3");
        out.hides("0.68.1 이상");
        assert_eq!(s.installed(), "atelier 1.2.3\n");
        assert_eq!(s.files(), ["atelier"]);
        let mode = fs::metadata(s.dest()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            s.requests(),
            [
                "latest".to_string(),
                format!("download/v1.2.3/{LINUX_ASSET}"),
                "download/v1.2.3/SHA256SUMS".to_string(),
            ]
        );
    });
}

#[test]
fn children_do_not_read_what_follows_the_script_on_stdin() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let run = s.run_script(format!("{SCRIPT}# unread input\n").as_bytes(), &[]);
        assert_eq!(run.code, Some(0));
        run.shows("status of 1.0.0");
        run.hides("stdin: ");
    });
}

#[test]
fn updates_a_lower_version() {
    in_each_shell(|s| {
        s.install_existing("0.68.1");
        s.publish_latest("1.0.0");

        let out = s.succeeds(&[]);

        out.shows("바꿨습니다: atelier 0.68.1 -> 1.0.0");
        assert_eq!(s.installed(), "atelier 1.0.0\n");
    });
}

#[test]
fn keeps_an_equal_or_higher_version_unless_a_version_is_named() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        for (installed, message) in [
            ("1.0.0", "이미 설치되어 있어 바꾸지 않았습니다"),
            ("1.0.0+local", "이미 설치되어 있어 바꾸지 않았습니다"),
            ("1.1.0-rc.1", "보다 높아 바꾸지 않았습니다"),
        ] {
            s.install_existing(installed);
            let out = s.succeeds(&[]);
            out.shows(message);
            out.shows(&format!("status of {installed}"));
            assert_eq!(s.installed(), format!("atelier {installed}\n"));
        }
        assert_eq!(s.requests(), ["latest"; 3]);
    });
}

#[test]
fn a_named_version_goes_back_and_does_not_ask_for_the_latest() {
    in_each_shell(|s| {
        s.install_existing("1.1.0");
        s.publish("1.0.0-rc.1");

        let out = s.succeeds(&["1.0.0-rc.1"]);

        out.shows("바꿨습니다: atelier 1.1.0 -> 1.0.0-rc.1");
        assert_eq!(s.installed(), "atelier 1.0.0-rc.1\n");
        assert!(!s.requests().contains(&"latest".to_string()));
    });
}

#[test]
fn a_named_version_that_is_installed_downloads_nothing() {
    in_each_shell(|s| {
        s.install_existing("1.0.0");
        s.succeeds(&["1.0.0"])
            .shows("이미 설치되어 있어 바꾸지 않았습니다");
        assert!(s.requests().is_empty());
    });
}

#[test]
fn an_unnamed_version_yields_to_one_installed_meanwhile() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        for (meanwhile, result) in [("0.9.0", "1.0.0"), ("1.0.0", "1.0.0"), ("1.1.0", "1.1.0")] {
            s.install_existing("0.8.0");
            s.during_download("SHA256SUMS", &s.install_other(meanwhile));
            let out = s.succeeds(&[]);
            if meanwhile == "0.9.0" {
                out.shows("바꿨습니다: atelier 0.9.0 -> 1.0.0");
            } else {
                out.shows("바꾸지 않았습니다:");
            }
            assert_eq!(s.installed(), format!("atelier {result}\n"));
        }
    });
}

#[test]
fn a_named_version_fails_when_another_was_installed_meanwhile() {
    in_each_shell(|s| {
        s.publish("1.0.0");
        for meanwhile in ["0.9.0", "1.0.0", "1.1.0"] {
            s.install_existing("0.8.0");
            s.during_download("SHA256SUMS", &s.install_other(meanwhile));
            s.fails(&["1.0.0"]).reports("설치하는 동안");
            assert_eq!(s.installed(), format!("atelier {meanwhile}\n"));
        }
    });
}

#[test]
fn fails_when_another_version_replaces_the_new_one_at_once() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let other = s.install_other("0.68.1");
        s.command("mv", &format!("\"$root/tools/mv\" \"$@\"\n{other}"));
        for args in [&[][..], &["1.0.0"]] {
            let error = s.fails(args);
            error.reports("설치한 직후");
            error.reports("0.68.1");
            fs::remove_file(s.dest()).unwrap();
        }
    });
}

#[test]
fn replaces_a_file_whose_version_is_unreadable_and_says_so() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        for body in [
            "#!/bin/sh\nexit 1\n",
            "#!/bin/sh\necho 'atelier unknown'\n",
            "#!/bin/sh\necho 'other 2.0.0'\n",
            "#!/bin/sh\necho 'atelier 2.0.0'\necho 'atelier 2.0.0'\n",
        ] {
            fs::create_dir_all(s.dir()).unwrap();
            write_executable(&s.dest(), body);
            s.succeeds(&[]).shows("버전을 읽을 수 없던 파일");
            assert_eq!(s.installed(), "atelier 1.0.0\n");
        }
    });
}

#[test]
fn refuses_a_directory_or_a_link_to_one() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let target = s.root().join("directory");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("kept"), "").unwrap();
        fs::create_dir_all(s.dir()).unwrap();

        symlink(&target, s.dest()).unwrap();
        s.fails(&[]).reports("폴더");
        assert_eq!(names(&target), ["kept"]);

        fs::remove_file(s.dest()).unwrap();
        fs::create_dir(s.dest()).unwrap();
        s.fails(&["1.0.0"]).reports("폴더");
        assert!(names(&s.dest()).is_empty());
        assert!(s.requests().is_empty());
    });
}

#[test]
fn removes_the_file_that_mv_put_into_a_directory_made_meanwhile() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.command(
            "mv",
            "mkdir \"$HOME/.local/bin/atelier\"\n\
             echo kept >\"$HOME/.local/bin/atelier/atelier\"\n\
             exec \"$root/tools/mv\" \"$@\"",
        );
        s.fails(&[]).reports("폴더");
        assert_eq!(names(&s.dest()), ["atelier"]);
        assert_eq!(
            fs::read_to_string(s.dest().join("atelier")).unwrap(),
            "kept\n"
        );
    });
}

#[test]
fn does_not_move_anything_when_a_directory_appeared_during_the_download() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.during_download("SHA256SUMS", "mkdir \"$HOME/.local/bin/atelier\"\n");
        s.command("mv", "echo moved >\"$root/moved\"\nexit 1");
        s.fails(&[]).reports("폴더");
        assert!(!s.root().join("moved").exists());
        assert!(names(&s.dest()).is_empty());
    });
}

#[test]
fn replaces_a_link_to_a_file_but_not_the_file() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        fs::create_dir_all(s.dir()).unwrap();
        let target = s.root().join("linked");
        write_executable(&target, &fake_atelier("0.9.0"));

        symlink(&target, s.dest()).unwrap();
        s.succeeds(&[]).shows("0.9.0 -> 1.0.0");
        assert_eq!(fs::read_to_string(&target).unwrap(), fake_atelier("0.9.0"));
        assert!(s.dest().symlink_metadata().unwrap().is_file());

        fs::remove_file(s.dest()).unwrap();
        let missing = s.root().join("missing");
        symlink(&missing, s.dest()).unwrap();
        s.succeeds(&[]);
        assert!(!missing.exists());
        assert!(s.dest().symlink_metadata().unwrap().is_file());
    });
}

fn assert_nothing_changes(message: &str, break_release: impl Fn(&Sandbox)) {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        break_release(s);

        s.fails(&[]).reports(message);
        assert!(names(&s.home_dir()).is_empty());

        s.install_existing("0.68.1");
        for args in [&[][..], &["1.0.0"]] {
            s.fails(args).reports(message);
            assert_eq!(s.installed(), "atelier 0.68.1\n");
            assert_eq!(s.files(), ["atelier"]);
        }
    });
}

#[test]
fn a_checksum_that_differs_changes_nothing() {
    assert_nothing_changes("sha256 이 SHA256SUMS 와 다릅니다", |s| {
        s.write_sums("1.0.0", &format!("{}  {LINUX_ASSET}\n", "0".repeat(64)));
    });
}

#[test]
fn a_checksum_list_without_the_asset_changes_nothing() {
    assert_nothing_changes("정확히 하나", |s| {
        let sums = s.sums("1.0.0").replace(LINUX_ASSET, "x-atelier.tar.gz");
        s.write_sums("1.0.0", &sums);
    });
}

#[test]
fn a_checksum_list_with_the_asset_twice_changes_nothing() {
    assert_nothing_changes("정확히 하나", |s| {
        s.write_sums("1.0.0", &s.sums("1.0.0").repeat(2));
    });
}

#[test]
fn a_binary_of_another_version_changes_nothing() {
    assert_nothing_changes("1.0.0 이(가) 아니라 1.0.1", |s| {
        s.publish_binary("1.0.0", LINUX_ASSET, &fake_atelier("1.0.1"));
    });
}

#[test]
fn a_binary_that_does_not_run_changes_nothing() {
    assert_nothing_changes("실행할 수 없습니다", |s| {
        s.publish_binary("1.0.0", LINUX_ASSET, "#!/bin/sh\nexit 1\n");
    });
}

#[test]
fn the_reason_a_binary_does_not_run_is_shown() {
    in_each_shell(|s| {
        let binary = "#!/bin/sh\necho 'missing library' >&2\nexit 1\n";
        s.publish_binary("1.0.0", LINUX_ASSET, binary);
        s.fails(&["1.0.0"]).reports("missing library");

        s.publish("1.0.0");
        s.command("chmod", "exec \"$root/tools/chmod\" 644 \"$2\"");
        let error = s.fails(&["1.0.0"]);
        error.reports("ermission denied");
        error.reports("noexec");
    });
}

#[test]
fn a_full_disk_is_not_reported_as_a_network_problem() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.during_download(LINUX_ASSET, "exit 23");
        let error = s.fails(&[]);
        error.reports("디스크");
        assert!(!error.stderr.contains("네트워크"), "{error}");
        assert!(names(&s.home_dir()).is_empty());
    });
}

#[test]
fn a_missing_asset_changes_nothing() {
    assert_nothing_changes("내려받지 못했습니다", |s| {
        fs::remove_file(s.release_dir("1.0.0").join(LINUX_ASSET)).unwrap();
    });
}

#[test]
fn a_missing_checksum_list_changes_nothing() {
    assert_nothing_changes("내려받지 못했습니다", |s| {
        fs::remove_file(s.release_dir("1.0.0").join("SHA256SUMS")).unwrap();
    });
}

#[test]
fn a_download_that_stops_halfway_changes_nothing() {
    assert_nothing_changes("내려받지 못했습니다", |s| {
        s.during_download(LINUX_ASSET, "echo partial >\"$out\"\nexit 18");
    });
}

#[test]
fn a_failing_mv_changes_nothing() {
    assert_nothing_changes("바꾸지 못했습니다", |s| s.command("mv", "exit 1"));
}

#[test]
fn a_failed_attestation_changes_nothing() {
    assert_nothing_changes(
        "attestation 검증에 실패했거나 GitHub 에 연결하지 못했습니다",
        |s| s.command("gh", &gh(true, false)),
    );
}

#[test]
fn a_binary_is_never_run_before_its_attestation_is_verified() {
    in_each_shell(|s| {
        let trace = s.root().join("executed");
        let binary = fake_atelier("1.0.0").replacen(
            '\n',
            &format!("\necho \"$1\" >>'{}'\n", trace.display()),
            1,
        );
        s.publish_binary("1.0.0", LINUX_ASSET, &binary);

        s.command("gh", &gh(true, false));
        s.fails(&["1.0.0"]).reports("gh-detail");
        assert!(!trace.exists());

        s.command("gh", &gh(true, true));
        s.succeeds(&["1.0.0"]);
        assert!(trace.exists());
    });
}

#[test]
fn an_install_folder_that_cannot_be_made_is_an_error() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        fs::write(s.home_dir().join(".local"), "a file").unwrap();
        s.fails(&[]).reports("만들 수 없습니다");
        assert_eq!(names(&s.home_dir()), [".local"]);
    });
}

#[test]
fn a_verified_attestation_is_tied_to_the_release_workflow() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.command("gh", &gh(true, true));

        let out = s.succeeds(&[]);

        out.shows("attestation 을 확인했습니다.");
        out.hides("확인하지 않았습니다");
        let log = fs::read_to_string(s.root().join("gh.log")).unwrap();
        assert!(log.lines().all(|line| line.starts_with("github.com ")));
        assert!(log.lines().last().unwrap().ends_with(&format!(
            "/{LINUX_ASSET} --repo kys0213/atelier \
             --signer-workflow kys0213/atelier/.github/workflows/release.yml"
        )));
    });
}

#[test]
fn an_unusable_gh_is_reported_as_not_checked() {
    in_each_shell(|s| {
        for (body, reason) in [
            (gh(false, true), "GitHub 로그인을 확인하지 못했습니다"),
            ("exit 1".to_string(), CANNOT_CHECK),
            ("echo 'verify without the flag'".to_string(), CANNOT_CHECK),
        ] {
            s.command("gh", &body);
            s.publish_latest("1.0.0");
            let out = s.succeeds(&[]);
            out.shows("attestation 은 확인하지 않았습니다");
            out.shows(reason);
            out.hides("확인했습니다");
            fs::remove_file(s.dest()).unwrap();
        }
    });
}

#[test]
fn a_gh_that_does_not_run_is_reported_without_naming_a_cause() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");

        s.command("gh", "kill -KILL $$");
        s.succeeds(&[]).shows(CANNOT_CHECK);
        fs::remove_file(s.dest()).unwrap();

        s.remove_command("gh");
        write_executable(&s.root().join("bin/gh"), "#!/no/such/interpreter\n");
        s.succeeds(&[]).shows(CANNOT_CHECK);
    });
}

#[test]
fn a_missing_grep_is_an_error_before_anything_is_made() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.command("gh", &gh(true, true));
        fs::remove_file(s.root().join("tools/grep")).unwrap();

        s.fails(&[]).reports("`grep` 명령이 필요합니다");

        assert!(names(&s.home_dir()).is_empty());
        assert!(s.requests().is_empty());
    });
}

#[test]
fn a_signal_during_a_slow_step_leaves_no_file_and_no_process() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let stop = |signal, code| {
            let mut installer = s.start(&[]);
            let child = installer.wait_until_blocked();
            assert!(is_running(&child));
            installer.signal(signal);
            assert_eq!(installer.exit_code(), Some(code), "{signal}");
            assert!(!is_running(&child));
            fs::remove_file(s.root().join("blocked")).unwrap();
        };

        s.during_download(LINUX_ASSET, BLOCK);
        for (signal, code) in [("INT", 130), ("TERM", 143), ("HUP", 129)] {
            stop(signal, code);
            assert!(names(&s.home_dir()).is_empty());
        }

        s.install_existing("0.68.1");
        assert_eq!(s.installed(), "atelier 0.68.1\n");
        s.during_download(LINUX_ASSET, "");
        s.command("gh", BLOCK);
        stop("TERM", 143);
        assert_eq!(s.files(), ["atelier"]);
        assert_eq!(s.installed(), "atelier 0.68.1\n");
    });
}

#[test]
fn picks_the_asset_for_the_machine() {
    in_each_shell(|s| {
        for (system, machine, translated, asset) in [
            ("Darwin", "arm64", "0", MAC_ASSET),
            ("Darwin", "x86_64", "1", MAC_ASSET),
            ("Linux", "x86_64", "", LINUX_ASSET),
        ] {
            s.uname(system, machine);
            s.command(
                "sysctl",
                &format!("[ \"$*\" = '-n sysctl.proc_translated' ] && echo {translated}"),
            );
            s.publish_binary("1.0.0", asset, &fake_atelier("1.0.0"));
            s.succeeds(&["1.0.0"]);
            assert!(s.requests().iter().any(|request| request.ends_with(asset)));
            fs::remove_file(s.dest()).unwrap();
            fs::remove_file(s.root().join("curl.log")).unwrap();
        }
    });
}

#[test]
fn refuses_other_machines() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        for (system, machine, sysctl) in [
            ("Darwin", "x86_64", "echo 0"),
            ("Darwin", "x86_64", "exit 1"),
            ("Linux", "aarch64", "exit 1"),
            ("FreeBSD", "amd64", "exit 1"),
        ] {
            s.uname(system, machine);
            s.command("sysctl", sysctl);
            let error = s.fails(&[]);
            error.reports(&format!("지원하지 않는 환경입니다: {system} {machine}"));
        }
        assert!(names(&s.home_dir()).is_empty());
        assert!(s.requests().is_empty());
    });
}

#[test]
fn refuses_malformed_version_arguments() {
    in_each_shell(|s| {
        for version in [
            "",
            "latest",
            "--help",
            "v1.0.0",
            "1.0",
            "01.0.0",
            "1.0.0-",
            "1.0.0-rc.01",
            "1.0.0+build",
            "1.0.0\n",
            "1.0.0\n1.0.0",
            "1.0.0/../v2.0.0",
        ] {
            s.fails(&[version]).reports("버전 형식");
        }
        s.fails(&["1.0.0", "1.0.1"]).reports("버전 하나만");
        assert!(names(&s.home_dir()).is_empty());
        assert!(s.requests().is_empty());
    });
}

#[test]
fn without_a_stable_release_nothing_changes_and_the_way_out_is_shown() {
    in_each_shell(|s| {
        s.redirect_latest_to("https://github.com/kys0213/atelier/releases");
        let error = s.fails(&[]);
        error.reports("정식 릴리즈가 아직 없습니다");
        error.reports("/releases/download/v<버전>/install.sh | sh -s -- <버전>");
        assert!(names(&s.home_dir()).is_empty());
    });
}

#[test]
fn an_unexpected_latest_redirect_is_an_error() {
    in_each_shell(|s| {
        for url in [
            "".to_string(),
            "https://github.com/login".to_string(),
            "https://github.com/kys0213/atelier/releases/tag/atelier/v0.68.1".to_string(),
            tag_url("1.0"),
            tag_url("1.0.0/../../x"),
        ] {
            s.redirect_latest_to(&url);
            s.fails(&[]).reports("최신 버전을 알 수 없습니다");
        }
        fs::remove_file(s.root().join("www/latest")).unwrap();
        s.fails(&[]).reports("최신 버전을 확인하지 못했습니다");
        assert!(names(&s.home_dir()).is_empty());
    });
}

#[test]
fn a_failing_status_does_not_change_the_result() {
    in_each_shell(|s| {
        s.redirect_latest_to(&tag_url("1.0.0"));
        let binary = fake_atelier_with_status("1.0.0", "echo partial; echo detail >&2; exit 3");
        s.publish_binary("1.0.0", LINUX_ASSET, &binary);
        for _ in ["installed", "unchanged"] {
            let out = s.succeeds(&[]);
            out.shows("옛 플러그인을 확인하지 못했습니다.");
            out.shows(ORDER);
            out.hides("partial");
        }
    });
}

/// `update` runs for `plugins update --yes`.
fn with_plugins(version: &str, update: &str) -> String {
    let plugins = format!(
        "plugins) case \"$*\" in 'plugins --help') ;; 'plugins update --yes') {update} ;; *) exit 2 ;; esac ;;\n*) exit 2"
    );
    fake_atelier(version).replace("*) exit 2", &plugins)
}

fn record_installed_skills(s: &Sandbox, record: &str) {
    let folder = s.home_dir().join(".atelier");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("install.json"), record).unwrap();
}

const RESTORE_PLUGIN: &str = "plugins uninstall --agent claude-code --restore-plugin\n";

/// Something is left of an installation that was removed.
const WITH_A_REST: &str =
    "{\n  \"schema\": 1,\n  \"agents\": {\n    \"claude-code\": {\n      \"removed\": true\n    }\n  }\n}\n";

const WITH_SKILLS: &str =
    "{\n  \"schema\": 1,\n  \"agents\": {\n    \"claude-code\": {\n      \"written\": {\n        \"folder\": \"1.1.0-1\"\n      }\n    }\n  }\n}\n";

/// The skills replaced the old plugin.
const WITH_MOVED_SKILLS: &str =
    "{\n  \"schema\": 1,\n  \"agents\": {\n    \"claude-code\": {\n      \"written\": {\n        \"folder\": \"1.1.0-1\"\n      },\n      \"moved\": {\n        \"version\": \"0.68.3\"\n      }\n    }\n  }\n}\n";

/// Stopped while it replaced the old plugin, after an earlier removal.
const WHILE_MOVING: &str =
    "{\n  \"schema\": 1,\n  \"agents\": {\n    \"claude-code\": {\n      \"written\": {\n        \"folder\": \"1.1.0-1\"\n      },\n      \"moved\": {\n        \"before\": {\n          \"removed\": true\n        }\n      }\n    }\n  }\n}\n";

#[test]
fn installed_skills_follow_the_version() {
    in_each_shell(|s| {
        s.redirect_latest_to(&tag_url("1.1.0"));
        let binary = with_plugins("1.1.0", "echo 'skills of 1.1.0'");
        s.publish_binary("1.1.0", LINUX_ASSET, &binary);
        s.succeeds(&[]).hides("skills of");

        for record in ["{ \"schema\": 1 }\n", WITH_A_REST] {
            record_installed_skills(s, record);
            s.succeeds(&[]).hides("맞추는 중");
        }

        record_installed_skills(s, WITH_SKILLS);
        s.install_existing("1.0.0");
        for told in ["바꿨습니다", "이미 설치되어"] {
            let out = s.succeeds(&[]);
            out.shows(told);
            out.shows("skills of 1.1.0");
        }
    });
}

#[test]
fn skills_that_do_not_follow_are_left_to_do() {
    in_each_shell(|s| {
        s.redirect_latest_to(&tag_url("1.1.0"));
        let binary = with_plugins("1.1.0", "echo 'why it failed'; exit 1");
        s.publish_binary("1.1.0", LINUX_ASSET, &binary);
        record_installed_skills(s, WITH_SKILLS);
        let out = s.succeeds(&[]);
        out.shows("why it failed");
        out.shows("plugins update");
        out.shows("status of 1.1.0");
    });
}

#[test]
fn a_version_without_skills_is_not_installed_over_them() {
    in_each_shell(|s| {
        s.install_existing("1.1.0");
        s.publish("1.0.0");
        for (record, command) in [
            (WITH_SKILLS, "plugins uninstall --agent claude-code\n"),
            (WITH_MOVED_SKILLS, RESTORE_PLUGIN),
            (WHILE_MOVING, RESTORE_PLUGIN),
        ] {
            record_installed_skills(s, record);
            s.fails(&["1.0.0"]).reports(command);
            assert_eq!(s.installed(), "atelier 1.1.0\n");
        }

        for record in ["{ \"schema\": 1 }\n", WITH_A_REST] {
            s.install_existing("1.1.0");
            record_installed_skills(s, record);
            s.succeeds(&["1.0.0"]);
            assert_eq!(s.installed(), "atelier 1.0.0\n");
        }
    });
}

#[test]
fn a_script_cut_anywhere_does_nothing() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let script = SCRIPT.as_bytes();
        let last_line = SCRIPT.trim_end().rfind('\n').unwrap();
        let complete = SCRIPT.trim_end().len();
        for cut in (0..last_line).step_by(151).chain(last_line..complete) {
            s.run_script(&script[..cut], &["1.0.0"]);
            assert!(names(&s.home_dir()).is_empty(), "cut at {cut}");
            assert!(s.requests().is_empty(), "cut at {cut}");
        }
    });
}

#[test]
fn says_when_the_install_folder_is_not_on_path_or_is_shadowed() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let missing = "셸 설정에 추가하세요";
        let shadowed = "가립니다: ";

        let out = s.succeeds(&[]);
        out.hides(missing);
        out.hides(shadowed);

        let commands = s.path.split_once(':').unwrap().1.to_string();
        s.path = commands.clone();
        let out = s.succeeds(&[]);
        out.shows(missing);
        out.hides(shadowed);

        s.command("atelier", "echo 'atelier 0.1.0'");
        s.path = format!("{commands}:{}", s.dir().display());
        let out = s.succeeds(&[]);
        out.hides(missing);
        out.shows(shadowed);

        s.remove_command("atelier");
        symlink(s.dest(), s.root().join("bin/atelier")).unwrap();
        s.path = commands;
        let out = s.succeeds(&[]);
        out.hides(missing);
        out.hides(shadowed);
    });
}

#[test]
fn refuses_a_home_that_is_not_an_absolute_folder() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let absent = format!("{}/absent", s.root().display());
        for home in [None, Some(""), Some("a home"), Some(&absent)] {
            s.home = home.map(str::to_string);
            s.fails(&[]).reports("HOME");
        }
        assert!(names(&s.home_dir()).is_empty());
        assert!(s.requests().is_empty());
        assert!(!s.root().join("absent").exists());
    });
}

#[test]
fn root_installs_only_into_a_home_that_root_owns() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        let owned_by = |owner: u32| {
            s.command(
                "ls",
                &format!("echo \"drwxr-xr-x 2 {owner} 20 64 Jan 1 00:00 $HOME/\""),
            )
        };
        s.command("id", "[ \"$*\" = -u ] && echo 0");

        owned_by(1000);
        let error = s.fails(&[]);
        error.reports("sudo 없이 다시 실행하세요");
        assert!(names(&s.home_dir()).is_empty());
        assert!(s.requests().is_empty());

        owned_by(0);
        s.succeeds(&[]);
        assert_eq!(s.installed(), "atelier 1.0.0\n");
    });
}

#[test]
fn uses_shasum_without_sha256sum_and_fails_without_both() {
    in_each_shell(|s| {
        s.publish_latest("1.0.0");
        s.remove_command("sha256sum");
        s.fails(&[]).reports("sha256sum");
        assert!(s.requests().is_empty());

        s.command(
            "shasum",
            &format!("[ \"$*\" = '-a 256' ] || exit 9\nexec {}", sha256_command()),
        );
        s.succeeds(&[]);
    });
}

#[test]
fn the_shared_version_table_holds_in_both_directions() {
    in_each_shell(|s| {
        let functions = SCRIPT.trim_end().rsplit_once('\n').unwrap().0;
        let table = include_str!("fixtures/semver-order.tsv");
        let mut calls = String::new();
        let mut expected = String::new();
        for line in table.lines() {
            let (lower, higher) = line.split_once('\t').unwrap();
            for (left, right, order) in [
                (lower, higher, "-1"),
                (higher, lower, "1"),
                (lower, lower, "0"),
                (higher, higher, "0"),
            ] {
                calls += &format!("version_order '{left}' '{right}'\n");
                expected += &format!("{order}\n");
            }
        }
        assert!(!calls.is_empty());
        let run = s.run_script(format!("{functions}\n{calls}").as_bytes(), &[]);
        assert_eq!((run.stdout, run.stderr), (expected, String::new()));
    });
}

/// Publishes the built `atelier` for this machine.
fn publish_built_binary(s: &mut Sandbox) {
    let host_asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some(MAC_ASSET),
        ("linux", "x86_64") => Some(LINUX_ASSET),
        _ => None,
    };
    if host_asset.is_some() {
        s.remove_command("uname");
    }
    let binary = env!("CARGO_BIN_EXE_atelier");
    s.publish_file(VERSION, host_asset.unwrap_or(LINUX_ASSET), binary.as_ref());
}

#[test]
fn installs_the_built_binary_and_shows_its_status() {
    in_each_shell(|s| {
        publish_built_binary(s);
        s.command(
            "claude",
            r#"echo '[{"id":"atelier@kys-claude-plugin","version":"0.68.0","scope":"user"}]'"#,
        );

        orca_inside::point_at_no_orca(&s.home_dir());
        let out = s.succeeds(&[VERSION]);

        out.shows(&format!("설치했습니다: atelier {VERSION}"));
        out.shows("경고: 0.68.1 보다 낮은 버전이 있습니다");
        out.shows("claude plugin update atelier@kys-claude-plugin --scope user");
        assert_eq!(s.installed(), format!("atelier {VERSION}\n"));
    });
}

#[test]
fn a_plugin_list_without_an_end_does_not_stop_the_installation() {
    in_each_shell(|s| {
        publish_built_binary(s);
        s.command("claude", "exec /usr/bin/head -c 1073741824 /dev/zero");

        orca_inside::point_at_no_orca(&s.home_dir());
        let out = s.succeeds(&[VERSION]);

        out.shows(&format!("설치했습니다: atelier {VERSION}"));
        out.shows("출력이 2 MiB 를 넘어 읽기를 멈췄습니다");
        assert_eq!(s.installed(), format!("atelier {VERSION}\n"));
    });
}
