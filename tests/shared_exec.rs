mod fake_command;

use atelier::shared::exec::{run, Finished, Stopped, OUTPUT_LIMIT};
use fake_command::add_command;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

const AMPLE: Duration = Duration::from_secs(60);

struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new(body: &str) -> Self {
        let home = TempDir::new().unwrap();
        std::fs::create_dir(home.path().join("folder")).unwrap();
        add_command(&home.path().join("tool"), body);
        Fixture { home }
    }

    /// `body` finds a file of `count` bytes at `$0.bytes`.
    fn writing(count: u64, body: &str) -> Self {
        let fx = Self::new(body);
        std::fs::write(
            fx.home.path().join("tool.bytes"),
            vec![b'x'; count as usize],
        )
        .unwrap();
        fx
    }

    fn folder(&self) -> PathBuf {
        self.home.path().join("folder")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(self.home.path().join("tool"));
        command.env("PATH", "/usr/bin:/bin");
        command.current_dir(self.folder());
        command
    }

    fn run(&self, limit: Duration) -> Result<Finished, Stopped> {
        run(&mut self.command(), &self.folder(), limit)
    }

    fn stdout(&self) -> String {
        String::from_utf8(self.run(AMPLE).unwrap().stdout).unwrap()
    }
}

fn is_running(pid: &str) -> bool {
    let signal = Command::new("/bin/kill").args(["-0", pid]).output();
    signal.unwrap().status.success()
}

#[test]
fn both_outputs_and_the_code_come_back() {
    let fx = Fixture::new("printf out; printf err >&2; exit 3");
    let finished = Finished {
        code: Some(3),
        stdout: b"out".to_vec(),
        stderr: b"err".to_vec(),
    };
    assert_eq!(fx.run(AMPLE).unwrap(), finished);
}

#[test]
fn a_signal_leaves_no_code() {
    assert_eq!(Fixture::new("kill -9 $$").run(AMPLE).unwrap().code, None);
}

#[test]
fn stdin_is_empty() {
    assert_eq!(Fixture::new("cat; printf end").stdout(), "end");
}

#[test]
fn the_output_files_have_no_name_while_the_program_runs() {
    let fx = Fixture::new("ls -A");
    let left_behind = fx
        .folder()
        .join(format!("{}-0.atelier.tmp", std::process::id()));
    std::fs::write(&left_behind, "mine").unwrap();
    let name = left_behind.file_name().unwrap().to_str().unwrap();
    assert_eq!(fx.stdout(), format!("{name}\n"));
    assert_eq!(std::fs::read_to_string(&left_behind).unwrap(), "mine");
}

#[test]
fn a_program_over_the_time_limit_is_ended() {
    let fx = Fixture::new("echo $$ > \"$0.pid\"; exec sleep 60");
    let mut limit = Duration::from_millis(200);
    let pid = loop {
        assert!(matches!(fx.run(limit), Err(Stopped::TimedOut)));
        match std::fs::read_to_string(fx.home.path().join("tool.pid")) {
            Ok(pid) if pid.ends_with('\n') => break pid.trim().to_string(),
            _ => limit *= 2,
        }
    };
    assert!(!is_running(&pid));
}

#[test]
fn a_process_left_behind_with_the_output_does_not_hold_up_the_result() {
    let fx = Fixture::new("sleep 60 & echo $!");
    let pid = fx.stdout().trim().to_string();
    let was_running = is_running(&pid);
    Command::new("/bin/kill").arg(&pid).status().unwrap();
    assert!(was_running);
}

#[test]
fn output_up_to_the_limit_is_whole_and_more_is_refused() {
    let answer = |count| Fixture::writing(count, "cat \"$0.bytes\"").run(AMPLE);
    let whole = answer(OUTPUT_LIMIT).unwrap();
    assert_eq!(whole.stdout.len() as u64, OUTPUT_LIMIT);
    let more = answer(OUTPUT_LIMIT + 1);
    assert!(matches!(more, Err(Stopped::TooMuchOutput)));
}

#[test]
fn a_program_that_wrote_too_much_is_ended_while_it_runs() {
    for body in [
        "cat \"$0.bytes\"; exec sleep 60",
        "cat \"$0.bytes\" >&2; exec sleep 60",
    ] {
        let fx = Fixture::writing(2 * OUTPUT_LIMIT, body);
        let stopped = fx.run(Duration::from_secs(20));
        assert!(matches!(stopped, Err(Stopped::TooMuchOutput)), "{body}");
    }
}

#[test]
fn a_missing_program_and_a_missing_folder_are_told_apart() {
    let fx = Fixture::new("");
    let mut missing = Command::new(fx.home.path().join("missing"));
    let stopped = run(&mut missing, &fx.folder(), AMPLE);
    assert!(matches!(stopped, Err(Stopped::NotStarted(_))));
    let stopped = run(&mut fx.command(), &fx.home.path().join("missing"), AMPLE);
    assert!(matches!(stopped, Err(Stopped::Io(_))));
}
