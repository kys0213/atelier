mod status_fake_claude;

use atelier::shared::executable::ResolvedCommand;
use atelier::status::core::claude_cli::{ClaudeCli, ListError, PluginList, OUTPUT_LIMIT};
use status_fake_claude::fake_command::write_executable;
use status_fake_claude::{assert_gone, is_alive, FakeClaude};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const AMPLE: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_millis(300);

/// How long the read took, without the wait for the reads of other tests.
fn timed_read(fake: &FakeClaude, timeout: Duration) -> (Result<Vec<u8>, ListError>, Duration) {
    static TURN: Mutex<()> = Mutex::new(());
    let command = ResolvedCommand {
        program: fake.program(),
        path: fake.dir("bin").into(),
    };
    let cli = ClaudeCli::new(command, timeout);
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Instant::now();
    (cli.read(), started.elapsed())
}

fn read(fake: &FakeClaude, timeout: Duration) -> Result<Vec<u8>, ListError> {
    timed_read(fake, timeout).0
}

fn assert_times_out_promptly(body: &str) {
    let fake = FakeClaude::script(body);
    let (result, took) = timed_read(&fake, SHORT);
    assert_eq!(result, Err(ListError::TimedOut(SHORT)));
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn asks_for_the_plugin_list_as_json() {
    let fake = FakeClaude::script("printf '%s|' \"$@\"");
    assert_eq!(read(&fake, AMPLE), Ok(b"plugin|list|--json|".to_vec()));
}

#[test]
fn stdin_is_empty_and_a_flood_on_stderr_does_not_block() {
    let fake = FakeClaude::script("/bin/cat\n/usr/bin/head -c 1000000 /dev/zero >&2\nprintf done");
    assert_eq!(read(&fake, AMPLE), Ok(b"done".to_vec()));
}

#[test]
fn output_larger_than_a_pipe_buffer_is_read_whole() {
    let output = "x".repeat(1_000_000);
    assert_eq!(
        read(&FakeClaude::printing(&output), AMPLE),
        Ok(output.into_bytes())
    );
}

#[test]
fn a_missing_program_is_not_found() {
    assert_eq!(
        read(&FakeClaude::absent(), AMPLE),
        Err(ListError::ClaudeNotFound)
    );
}

#[test]
fn a_program_without_its_interpreter_is_not_reported_as_missing() {
    let fake = FakeClaude::absent();
    write_executable(&fake.program(), "#!/nonexistent/node\n");
    assert_eq!(read(&fake, AMPLE), Err(ListError::InterpreterNotFound));
}

#[test]
fn a_program_that_cannot_be_executed_is_an_io_error() {
    let fake = FakeClaude::absent();
    std::fs::write(fake.program(), "").unwrap();
    assert!(matches!(read(&fake, AMPLE), Err(ListError::Io(_))));
}

#[test]
fn a_failing_program_reports_its_exit_code_not_its_output() {
    let fake = FakeClaude::script("printf '[]'\nexit 3");
    assert_eq!(read(&fake, AMPLE), Err(ListError::Failed(Some(3))));
}

#[test]
fn a_program_ended_by_a_signal_has_no_exit_code() {
    let fake = FakeClaude::script("kill -9 $$");
    assert_eq!(read(&fake, AMPLE), Err(ListError::Failed(None)));
}

#[test]
fn the_program_can_be_ended_by_sigterm() {
    for _ in 0..2 {
        let fake = FakeClaude::script("kill -TERM $$\nexit 3");
        assert_eq!(read(&fake, AMPLE), Err(ListError::Failed(None)));
    }
}

#[test]
fn a_hanging_program_times_out() {
    assert_times_out_promptly("exec /bin/sleep 10");
}

#[test]
fn a_program_that_closes_stdout_and_hangs_times_out() {
    assert_times_out_promptly("printf '[]'\nexec >&-\nexec /bin/sleep 10");
}

#[test]
fn a_grandchild_holding_the_pipe_does_not_outlast_the_timeout() {
    assert_times_out_promptly("/bin/sleep 10 &\nprintf '[]'");
}

#[test]
fn a_program_over_the_limit_is_gone_when_the_read_returns() {
    let fake = FakeClaude::script("echo $$ > \"${0%/*}/pid\"\nexec /bin/sleep 10");
    let limit = Duration::from_secs(2);
    let (result, took) = timed_read(&fake, limit);
    assert_eq!(result, Err(ListError::TimedOut(limit)));
    assert!(took < Duration::from_secs(8), "{took:?}");

    let pid = fake.noted("pid").unwrap();
    assert!(!is_alive(&pid), "process {pid} is still there");
}

#[test]
fn output_is_read_up_to_the_limit() {
    let printing =
        |size: usize| FakeClaude::script(&format!("exec /usr/bin/head -c {size} /dev/zero"));
    let size_read = |size| read(&printing(size), AMPLE).map(|output| output.len());
    assert_eq!(size_read(OUTPUT_LIMIT), Ok(OUTPUT_LIMIT));
    for size in [OUTPUT_LIMIT + 1, 64 * OUTPUT_LIMIT] {
        assert_eq!(size_read(size), Err(ListError::TooMuchOutput(OUTPUT_LIMIT)));
    }
}

#[test]
fn everything_the_program_started_is_gone_over_a_limit() {
    let family = "/bin/sleep 20 &\necho $! >\"${0%/*}/child\"\n\
                  ( /bin/sleep 20 & echo $! >\"${0%/*}/grandchild\" )\n";
    let flood = format!("/usr/bin/head -c {} /dev/zero &\nwait", 64 * OUTPUT_LIMIT);
    for (body, limit, error) in [
        (
            flood.as_str(),
            AMPLE,
            ListError::TooMuchOutput(OUTPUT_LIMIT),
        ),
        (
            "wait",
            Duration::from_secs(2),
            ListError::TimedOut(Duration::from_secs(2)),
        ),
        (
            "exit 0",
            Duration::from_secs(2),
            ListError::TimedOut(Duration::from_secs(2)),
        ),
    ] {
        let fake = FakeClaude::script(&format!("{family}{body}"));
        let result = read(&fake, limit).map(|output| output.len());
        assert_eq!(result, Err(error), "{body}");
        for name in ["child", "grandchild"] {
            assert_gone(&fake.noted(name).unwrap());
        }
    }
}

#[test]
fn what_a_finished_program_left_running_is_not_touched() {
    for (exit, expected) in [
        (0, Ok(b"[]".to_vec())),
        (3, Err(ListError::Failed(Some(3)))),
    ] {
        let fake = FakeClaude::script(&format!(
            "/bin/sleep 5 >/dev/null 2>&1 &\necho $! >\"${{0%/*}}/child\"\nprintf '[]'\nexit {exit}"
        ));
        assert_eq!(read(&fake, AMPLE), expected);
        std::thread::sleep(Duration::from_millis(200));
        assert!(is_alive(&fake.noted("child").unwrap()), "exit {exit}");
    }
}
