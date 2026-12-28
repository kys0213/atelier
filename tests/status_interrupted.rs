//! Signals that reach `atelier status` while `claude` runs in a process group of
//! its own, where the signals of the terminal do not reach it.

mod status_fake_claude;

use atelier::shared::executable::ResolvedCommand;
use atelier::status::core::claude_cli::{ClaudeCli, PluginList};
use status_fake_claude::{assert_gone, FakeClaude};
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];
/// macOS writes a crash report for every process that SIGQUIT ends.
const SIGNALS_WITHOUT_A_REPORT: [libc::c_int; 3] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM];

/// Starts `atelier status` with this disposition for `SIGNALS`, whatever the
/// test inherited, and waits until the fake has noted its process ids.
fn start(fake: &FakeClaude, disposition: libc::sighandler_t) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
    command
        .arg("status")
        .env_clear()
        .env("PATH", fake.dir("bin"))
        .env("HOME", fake.dir("home"))
        .current_dir(fake.dir("work"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    // SAFETY: `signal` may be called between fork and exec.
    unsafe {
        command.pre_exec(move || {
            for signal in SIGNALS {
                libc::signal(signal, disposition);
            }
            Ok(())
        });
    }
    let atelier = command.spawn().unwrap();
    let started = Instant::now();
    while fake.noted("leader").is_none() {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    atelier
}

fn send(signal: libc::c_int, process: &Child) {
    let pid = libc::pid_t::try_from(process.id()).unwrap();
    // SAFETY: no memory is involved, and the process is not waited for yet.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
}

fn quiet(seconds: u32) -> FakeClaude {
    FakeClaude::script(&format!(
        "/bin/sleep 20 >/dev/null &\necho $! >\"${{0%/*}}/child\"\n\
         echo $$ >\"${{0%/*}}/leader\"\n/bin/sleep {seconds}\nprintf '[]'"
    ))
}

#[test]
fn a_signal_to_atelier_alone_ends_everything_and_atelier() {
    for signal in SIGNALS_WITHOUT_A_REPORT {
        let fake = quiet(20);
        let mut atelier = start(&fake, libc::SIG_DFL);
        let sent = Instant::now();
        send(signal, &atelier);
        assert_eq!(atelier.wait().unwrap().signal(), Some(signal));
        assert!(sent.elapsed() < Duration::from_secs(3), "{signal}");
        for name in ["leader", "child"] {
            assert_gone(&fake.noted(name).unwrap());
        }
    }
}

#[test]
fn a_signal_ends_a_program_that_closed_its_output() {
    let fake = FakeClaude::script(
        "exec >&-\n/bin/sleep 20 &\necho $! >\"${0%/*}/child\"\n\
         echo $$ >\"${0%/*}/leader\"\nwait",
    );
    let mut atelier = start(&fake, libc::SIG_DFL);
    // By now `atelier` has asked at least once whether the program still runs.
    std::thread::sleep(Duration::from_millis(300));
    let sent = Instant::now();
    send(libc::SIGTERM, &atelier);
    assert_eq!(atelier.wait().unwrap().signal(), Some(libc::SIGTERM));
    assert!(sent.elapsed() < Duration::from_secs(3));
    for name in ["leader", "child"] {
        assert_gone(&fake.noted(name).unwrap());
    }
}

#[test]
fn a_signal_that_was_ignored_before_stays_ignored() {
    let fake = quiet(1);
    let mut atelier = start(&fake, libc::SIG_IGN);
    for signal in SIGNALS_WITHOUT_A_REPORT {
        send(signal, &atelier);
    }
    let mut report = String::new();
    let mut stdout = atelier.stdout.take().unwrap();
    stdout.read_to_string(&mut report).unwrap();
    assert!(atelier.wait().unwrap().success());
    assert!(report.contains("설치되어 있지 않습니다"), "{report}");
}

fn dispositions() -> Vec<libc::sighandler_t> {
    let current = |signal| {
        // SAFETY: zeroes are a valid `sigaction`, and a null new action only asks.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            assert_eq!(libc::sigaction(signal, std::ptr::null(), &mut action), 0);
            action.sa_sigaction
        }
    };
    SIGNALS.map(current).to_vec()
}

#[test]
fn the_signals_work_as_before_after_the_read() {
    let before = dispositions();
    for body in ["printf '[]'", "exit 3", "exec /bin/sleep 20"] {
        let fake = FakeClaude::script(body);
        let command = ResolvedCommand {
            program: fake.program(),
            path: fake.dir("bin").into(),
        };
        let _ = ClaudeCli::new(command, Duration::from_millis(500)).read();
        assert_eq!(dispositions(), before, "{body}");
    }
}
