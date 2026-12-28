//! `atelier status` with a `claude` that prints far too much. Every fake ends by
//! itself and prints at most 1 GiB.

mod status_fake_claude;

use atelier::status::core::claude_cli::OUTPUT_LIMIT;
use predicates::str::contains;
use status_fake_claude::FakeClaude;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
const FLOOD: &str = "/usr/bin/head -c 1073741824 /dev/zero";
const TOO_MUCH: &str =
    "확인하지 못했습니다: `claude plugin list --json` 의 출력이 2 MiB 를 넘어 읽기를 멈췄습니다.";
const TIMED_OUT: &str = "`claude plugin list --json` 이 5초 안에 끝나지 않았습니다";

fn assert_reported(fake: &FakeClaude, text: &str) -> Duration {
    let started = Instant::now();
    fake.atelier()
        .arg("status")
        .assert()
        .code(0)
        .stderr("")
        .stdout(contains(text));
    started.elapsed()
}

/// An empty list, then spaces up to `size` bytes.
fn padded_list(size: usize) -> FakeClaude {
    FakeClaude::script(&format!(
        "printf '[]'\n/usr/bin/head -c {} /dev/zero | /usr/bin/tr '\\0' ' '",
        size - 2
    ))
}

#[test]
fn a_list_of_exactly_the_limit_is_read() {
    assert_reported(&padded_list(OUTPUT_LIMIT), "설치되어 있지 않습니다");
}

#[test]
fn a_list_one_byte_over_the_limit_is_not_read() {
    assert_reported(&padded_list(OUTPUT_LIMIT + 1), TOO_MUCH);
}

#[test]
fn a_flood_on_stdout_ends_before_the_time_limit() {
    for body in [
        FLOOD.to_string(),
        format!("{FLOOD} >&2 &\n{FLOOD}"),
        format!(
            "/usr/bin/head -c {} /dev/zero\nexec /bin/sleep 20",
            OUTPUT_LIMIT + 1
        ),
    ] {
        let elapsed = assert_reported(&FakeClaude::script(&body), TOO_MUCH);
        assert!(elapsed < Duration::from_secs(5), "{body}: {elapsed:?}");
    }
}

#[test]
fn a_flood_on_stderr_ends_at_the_time_limit() {
    let fake = FakeClaude::script(
        "n=0\nwhile [ $n -lt 200 ]; do\n  /usr/bin/head -c 1048576 /dev/zero >&2\n  \
         /bin/sleep 0.1\n  n=$((n + 1))\ndone",
    );
    let elapsed = assert_reported(&fake, TIMED_OUT);
    assert!(elapsed < Duration::from_secs(15), "{elapsed:?}");
}

#[test]
fn a_program_that_stops_printing_and_hangs_ends_at_the_time_limit() {
    let fake = FakeClaude::script("printf '['\n/bin/sleep 20");
    let elapsed = assert_reported(&fake, TIMED_OUT);
    assert!(elapsed < Duration::from_secs(15), "{elapsed:?}");
}

/// The most memory `atelier status` or a process it waited for held at once.
#[expect(clippy::zombie_processes, reason = "`wait4` waits for it")]
fn peak_memory(printed: usize) -> usize {
    let fake = FakeClaude::script(&format!("exec /usr/bin/head -c {printed} /dev/zero"));
    let mut atelier = Command::new(env!("CARGO_BIN_EXE_atelier"))
        .arg("status")
        .env_clear()
        .env("PATH", fake.dir("bin"))
        .env("HOME", fake.dir("home"))
        .current_dir(fake.dir("work"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut report = String::new();
    let mut stdout = atelier.stdout.take().unwrap();
    stdout.read_to_string(&mut report).unwrap();

    let pid = libc::pid_t::try_from(atelier.id()).unwrap();
    let mut status = 0;
    // SAFETY: zeroes are a valid `rusage`, and both pointers live through the call.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::wait4(pid, &mut status, 0, &mut usage), pid);
        usage
    };
    assert_eq!(status, 0);
    assert!(report.contains(TOO_MUCH), "{report}");
    // macOS counts bytes and Linux counts KiB.
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    usize::try_from(usage.ru_maxrss).unwrap() * unit
}

#[test]
fn memory_does_not_grow_with_the_output() {
    let (little, much) = (
        peak_memory(4 * OUTPUT_LIMIT),
        peak_memory(64 * OUTPUT_LIMIT),
    );
    assert!(little < 32 * MIB, "{little}");
    assert!(much < little + 8 * MIB, "{little} -> {much}");
}
