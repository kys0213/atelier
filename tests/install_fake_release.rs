//! A temporary HOME, a fake release server and fake commands for `install.sh`.
#![allow(dead_code)]

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

pub const SCRIPT: &str = include_str!("../install.sh");
pub const LINUX_ASSET: &str = "atelier-x86_64-unknown-linux-musl.tar.gz";
pub const MAC_ASSET: &str = "atelier-aarch64-apple-darwin.tar.gz";

const WARM_UP: &str = "warm-up";
const HUP: i32 = 1;
const INT: i32 = 2;
const TERM: i32 = 15;

extern "C" {
    fn signal(number: i32, handler: usize) -> usize;
}

const TIMEOUT: Duration = Duration::from_secs(60);
const TOOLS: &[&str] = &[
    "awk", "cat", "chmod", "cp", "env", "grep", "gzip", "id", "ls", "mkdir", "mktemp", "mv", "rm",
    "rmdir", "sleep", "sysctl", "tar", "uname",
];

const FAKE_CURL: &str = r#"
root=${0%/*}/..
printf '%s\n' "$*" >>"$root/curl.log"
[ "$1" = -q ] || exit 90
shift
out= follow= write= https= tls= connect= limit= time= fail=
while [ "$#" -gt 0 ]; do
  case $1 in
    -o) out=$2; shift ;;
    -w) write=$2; shift ;;
    -L) follow=1 ;;
    -fsS) fail=1 ;;
    --proto) [ "$2" = "=https" ] && https=1; shift ;;
    --tlsv1.2) tls=1 ;;
    --connect-timeout) connect=1; shift ;;
    --speed-limit) limit=1; shift ;;
    --speed-time) time=1; shift ;;
    https://github.com/kys0213/atelier/releases/*) url=$1 ;;
    *) exit 91 ;;
  esac
  shift
done
[ "$https$tls$connect$limit$time$fail" = 111111 ] || exit 92
name=${url##*/}
[ ! -f "$root/during/$name" ] || . "$root/during/$name"
source=$root/www/${url#https://github.com/kys0213/atelier/releases/}
if [ ! -f "$source" ]; then
  echo "curl: (22) The requested URL returned error: 404" >&2
  exit 22
fi
if [ "$name" = latest ]; then
  [ -z "$follow" ] && [ "$out" = /dev/null ] && [ "$write" = '%{redirect_url}' ] || exit 93
  exec cat "$source"
fi
[ -n "$follow" ] || exit 94
exec cp "$source" "$out"
"#;

/// Tells the test its process id, then waits to be killed.
pub const BLOCK: &str = "echo $$ >\"$root/blocked.tmp\"\n\
     cp \"$root/blocked.tmp\" \"$root/blocked\"\n\
     exec sleep 60";

#[derive(Clone, Debug)]
pub struct Shell {
    program: PathBuf,
    args: Vec<&'static str>,
    busybox: bool,
}

/// `INSTALL_TEST_BUSYBOX` names a BusyBox binary that then provides both the
/// shell and the commands.
fn shells() -> Vec<Shell> {
    if let Some(program) = std::env::var_os("INSTALL_TEST_BUSYBOX") {
        return vec![Shell {
            program: program.into(),
            args: vec!["sh"],
            busybox: true,
        }];
    }
    let programs: &[&str] = if cfg!(target_os = "macos") {
        &["/bin/sh", "/bin/bash", "/bin/dash"]
    } else {
        &["/bin/dash", "/bin/bash"]
    };
    programs
        .iter()
        .map(|program| Shell {
            program: program.into(),
            args: vec![],
            busybox: false,
        })
        .collect()
}

pub fn in_each_shell(test: impl Fn(&mut Sandbox)) {
    for shell in shells() {
        assert!(shell.program.exists(), "{shell:?} is not installed");
        eprintln!("--- {shell:?}");
        test(&mut Sandbox::new(shell));
    }
}

pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    #[track_caller]
    pub fn shows(&self, text: &str) {
        assert!(self.stdout.contains(text), "stdout lacks {text:?}\n{self}");
    }

    #[track_caller]
    pub fn hides(&self, text: &str) {
        assert!(!self.stdout.contains(text), "stdout has {text:?}\n{self}");
    }

    #[track_caller]
    pub fn reports(&self, text: &str) {
        assert!(self.stderr.contains(text), "stderr lacks {text:?}\n{self}");
    }
}

impl std::fmt::Display for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            code,
            stdout,
            stderr,
        } = self;
        write!(f, "exit {code:?}\n[stdout]\n{stdout}\n[stderr]\n{stderr}")
    }
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

pub struct Sandbox {
    tmp: tempfile::TempDir,
    shell: Shell,
    /// `None` leaves HOME unset.
    pub home: Option<String>,
    pub path: String,
}

impl Sandbox {
    fn new(shell: Shell) -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["a home", "bin", "tools", "www", "during"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        let root = tmp.path().to_str().unwrap().to_string();
        let sandbox = Self {
            tmp,
            shell,
            home: Some(format!("{root}/a home")),
            path: format!("{root}/a home/.local/bin:{root}/bin:{root}/tools"),
        };
        for tool in TOOLS {
            let target = match sandbox.shell.busybox {
                true => sandbox.shell.program.clone(),
                false => system_command(tool).unwrap_or_else(|| panic!("no {tool}")),
            };
            std::os::unix::fs::symlink(target, sandbox.root().join("tools").join(tool)).unwrap();
        }
        sandbox.command("sha256sum", &format!("exec {} \"$@\"", sha256_command()));
        sandbox.command("curl", FAKE_CURL);
        sandbox.uname("Linux", "x86_64");
        sandbox
    }

    pub fn root(&self) -> &Path {
        self.tmp.path()
    }

    pub fn home_dir(&self) -> PathBuf {
        self.root().join("a home")
    }

    pub fn dir(&self) -> PathBuf {
        self.home_dir().join(".local/bin")
    }

    pub fn dest(&self) -> PathBuf {
        self.dir().join("atelier")
    }

    /// `$root` in `body` is this sandbox.
    ///
    /// macOS scans a new executable before its first run, one at a time, and the
    /// wait behind other new files can exceed a time limit. So sandboxes share
    /// the script, and it runs once here, where nothing limits the wait.
    pub fn command(&self, name: &str, body: &str) {
        let script =
            format!("#!/bin/sh\nroot=${{0%/*}}/..\n[ \"$1\" != {WARM_UP} ] || exit 0\n{body}\n");
        let shared = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fake-{:x}", Sha256::digest(&script)));
        if !shared.exists() {
            let staged = shared.with_file_name(self.root().file_name().unwrap());
            write_executable(&staged, &script);
            fs::rename(staged, &shared).unwrap();
        }
        let warmed = Command::new(&shared).arg(WARM_UP).status().unwrap();
        assert!(warmed.success());
        let link = self.root().join("bin").join(name);
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(shared, link).unwrap();
    }

    pub fn remove_command(&self, name: &str) {
        fs::remove_file(self.root().join("bin").join(name)).unwrap();
    }

    /// `body` runs inside the fake `curl` before it answers for `name`.
    pub fn during_download(&self, name: &str, body: &str) {
        fs::write(self.root().join("during").join(name), body).unwrap();
    }

    pub fn uname(&self, system: &str, machine: &str) {
        self.command(
            "uname",
            &format!("case $1 in -s) echo {system} ;; -m) echo {machine} ;; esac"),
        );
    }

    pub fn redirect_latest_to(&self, url: &str) {
        fs::write(self.root().join("www/latest"), url).unwrap();
    }

    pub fn publish(&self, version: &str) {
        self.publish_binary(version, LINUX_ASSET, &fake_atelier(version));
    }

    pub fn publish_latest(&self, version: &str) {
        self.publish(version);
        self.redirect_latest_to(&tag_url(version));
    }

    pub fn publish_binary(&self, version: &str, asset: &str, binary: &str) {
        let staged = self.root().join("staged");
        fs::write(&staged, binary).unwrap();
        self.publish_file(version, asset, &staged);
    }

    pub fn publish_file(&self, version: &str, asset: &str, binary: &Path) {
        let staging = tempfile::TempDir::new().unwrap();
        fs::copy(binary, staging.path().join("atelier")).unwrap();
        for name in ["LICENSE", "THIRD-PARTY-LICENSES.md"] {
            fs::write(staging.path().join(name), name).unwrap();
        }
        let release = self.release_dir(version);
        fs::create_dir_all(&release).unwrap();
        let packed = Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-czf")
            .arg(release.join(asset))
            .arg("-C")
            .arg(staging.path())
            .args(["atelier", "LICENSE", "THIRD-PARTY-LICENSES.md"])
            .status()
            .unwrap();
        assert!(packed.success());
        let hash = Sha256::digest(fs::read(release.join(asset)).unwrap());
        self.write_sums(
            version,
            &format!("{}  other.tar.gz\n{hash:x}  {asset}\n", "0".repeat(64)),
        );
    }

    pub fn release_dir(&self, version: &str) -> PathBuf {
        self.root().join(format!("www/download/v{version}"))
    }

    pub fn sums(&self, version: &str) -> String {
        fs::read_to_string(self.release_dir(version).join("SHA256SUMS")).unwrap()
    }

    pub fn write_sums(&self, version: &str, sums: &str) {
        fs::write(self.release_dir(version).join("SHA256SUMS"), sums).unwrap();
    }

    pub fn install_existing(&self, version: &str) {
        fs::create_dir_all(self.dir()).unwrap();
        write_executable(&self.dest(), &fake_atelier(version));
    }

    /// A shell command for the fakes that replaces the installed file, as
    /// another installer would.
    pub fn install_other(&self, version: &str) -> String {
        let other = self.root().join(format!("other-{version}"));
        write_executable(&other, &fake_atelier(version));
        format!("cp \"$root/other-{version}\" \"$HOME/.local/bin/atelier\"\n")
    }

    pub fn installed(&self) -> String {
        let output = Command::new(self.dest()).arg("--version").output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    pub fn files(&self) -> Vec<String> {
        names(&self.dir())
    }

    pub fn requests(&self) -> Vec<String> {
        fs::read_to_string(self.root().join("curl.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.split("/releases/").nth(1).unwrap().to_string())
            .collect()
    }

    pub fn run(&self, args: &[&str]) -> Run {
        self.run_script(SCRIPT.as_bytes(), args)
    }

    pub fn run_script(&self, script: &[u8], args: &[&str]) -> Run {
        let mut command = assert_cmd::Command::from_std(self.shell_command(args));
        let run = Run::from(
            command
                .write_stdin(script)
                .timeout(TIMEOUT)
                .output()
                .unwrap(),
        );
        self.assert_no_leftovers();
        run
    }

    #[track_caller]
    pub fn succeeds(&self, args: &[&str]) -> Run {
        let run = self.run(args);
        assert_eq!(run.code, Some(0), "{run}");
        assert_eq!(run.stderr, "", "{run}");
        run
    }

    #[track_caller]
    pub fn fails(&self, args: &[&str]) -> Run {
        let run = self.run(args);
        assert_eq!(run.code, Some(1), "{run}");
        run.reports("오류: ");
        run
    }

    pub fn start(&self, args: &[&str]) -> Installer {
        let output = self.root().join("stderr");
        let mut command = self.shell_command(args);
        // A shell cannot trap a signal that was ignored when it started, and a
        // child inherits that from the test process. 0 is SIG_DFL.
        unsafe {
            command.pre_exec(|| {
                for number in [HUP, INT, TERM] {
                    signal(number, 0);
                }
                Ok(())
            });
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(File::create(&output).unwrap())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        std::io::Write::write_all(&mut stdin, SCRIPT.as_bytes()).unwrap();
        Installer {
            child,
            root: self.root().to_path_buf(),
        }
    }

    pub fn assert_no_leftovers(&self) {
        for name in self.files() {
            assert!(!name.contains("atelier-install"), "{name} is left");
        }
    }

    fn shell_command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.shell.program);
        command.args(&self.shell.args).arg("-s");
        if !args.is_empty() {
            command.arg("--").args(args);
        }
        command
            .env_clear()
            .env("PATH", &self.path)
            .current_dir(self.root());
        if let Some(home) = &self.home {
            command.env("HOME", home);
        }
        command
    }
}

pub struct Installer {
    child: Child,
    root: PathBuf,
}

impl Installer {
    /// The process id of the fake that runs `BLOCK`.
    pub fn wait_until_blocked(&mut self) -> String {
        let blocked = self.root.join("blocked");
        let mut pid = String::new();
        self.poll("reach the blocking command", |_| {
            pid = fs::read_to_string(&blocked).unwrap_or_default();
            pid.ends_with('\n')
        });
        pid.trim().to_string()
    }

    pub fn signal(&self, name: &str) {
        let sent = Command::new("/bin/kill")
            .args([&format!("-{name}"), &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
    }

    pub fn exit_code(&mut self) -> Option<i32> {
        let mut code = None;
        self.poll("exit", |child| match child.try_wait().unwrap() {
            Some(status) => {
                code = status.code();
                true
            }
            None => false,
        });
        code
    }

    /// The installer's processes, files and messages.
    fn state(&self) -> String {
        let list = Command::new("/bin/ps")
            .args(["-ax", "-o", "pid=,ppid=,stat=,etime=,command="])
            .output()
            .map(|output| output.stdout)
            .unwrap_or_default();
        let list = String::from_utf8_lossy(&list);
        let mut family = vec![self.child.id().to_string()];
        let mut processes = String::new();
        while let Some(pid) = family.pop() {
            for line in list.lines() {
                let fields: Vec<&str> = line.split_whitespace().take(2).collect();
                if fields[0] == pid {
                    processes += &format!("{line}\n");
                } else if fields[1] == pid {
                    family.push(fields[0].to_string());
                }
            }
        }
        let install_dir = self.root.join("a home/.local/bin");
        let work: Vec<_> = names(&install_dir)
            .into_iter()
            .map(|name| (names(&install_dir.join(&name)), name))
            .collect();
        let messages = fs::read_to_string(self.root.join("stderr")).unwrap_or_default();
        format!("[processes]\n{processes}[files]\n{work:?}\n[stderr]\n{messages}")
    }

    fn poll(&mut self, goal: &str, mut done: impl FnMut(&mut Child) -> bool) {
        let started = Instant::now();
        while !done(&mut self.child) {
            if started.elapsed() > TIMEOUT / 2 {
                let state = self.state();
                let _ = self.child.kill();
                panic!("the installer did not {goal}\n{state}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub fn is_running(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect(),
        Err(_) => vec![],
    };
    names.sort();
    names
}

pub fn tag_url(version: &str) -> String {
    format!("https://github.com/kys0213/atelier/releases/tag/v{version}")
}

pub fn fake_atelier(version: &str) -> String {
    fake_atelier_with_status(
        version,
        &format!("if read -r line; then echo \"stdin: $line\"; fi; echo 'status of {version}'"),
    )
}

pub fn fake_atelier_with_status(version: &str, status: &str) -> String {
    format!(
        "#!/bin/sh\ncase $1 in\n--version) echo 'atelier {version}' ;;\nstatus) {status} ;;\n*) exit 2 ;;\nesac\n"
    )
}

/// Linux refuses to execute a file that any process holds open for writing
/// (ETXTBSY), and a child forked by a parallel test inherits this process's
/// descriptors. A separate shell does the writing.
pub fn write_executable(path: &Path, body: &str) {
    let written = Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(body)
        .status()
        .unwrap();
    assert!(written.success());
}

pub fn sha256_command() -> String {
    match system_command("sha256sum") {
        Some(path) => path.display().to_string(),
        None => format!("{} -a 256", system_command("shasum").unwrap().display()),
    }
}

fn system_command(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
}
