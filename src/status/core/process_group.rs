//! Runs one program in a process group of its own and ends the whole group.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdout, Command, ExitStatus};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

const ENDING_SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

static ALONE: Mutex<()> = Mutex::new(());
/// The group that a signal to this process ends too. 0 when there is none.
static GROUP: AtomicI32 = AtomicI32::new(0);
/// A signal that came while `GROUP` was 0. 0 when there is none.
static PENDING: AtomicI32 = AtomicI32::new(0);

/// A terminal does not send its signals to the group. So the signals that end
/// this process end the group first for as long as this value lives. Dropping it
/// ends the group unless the program was seen to end by itself.
///
/// A caller of this library may have handlers of its own for these signals. They
/// are not called while the program runs: the signal ends this process. Any other
/// thread of the caller that does not block these signals can run the handler of
/// this module.
pub struct ProcessGroup {
    /// `None` before the start, and again after it was waited for: the system
    /// can then give its id to another process.
    leader: Option<Child>,
    replaced: Vec<(libc::c_int, libc::sigaction)>,
    _alone: MutexGuard<'static, ()>,
}

impl ProcessGroup {
    pub fn new() -> Self {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        Self {
            leader: None,
            replaced: ENDING_SIGNALS.into_iter().filter_map(catch).collect(),
            _alone: alone,
        }
    }

    pub fn start(&mut self, command: &mut Command) -> io::Result<Option<ChildStdout>> {
        let mut leader = command.process_group(0).spawn()?;
        let stdout = leader.stdout.take();
        guard(&leader);
        self.leader = Some(leader);
        Ok(stdout)
    }

    /// `None` while the program runs.
    pub fn exit_status(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(mut leader) = self.leader.take() else {
            return Ok(None);
        };
        GROUP.store(0, Ordering::SeqCst);
        let status = leader.try_wait()?;
        if status.is_none() {
            guard(&leader);
            self.leader = Some(leader);
        }
        Ok(status)
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(mut leader) = self.leader.take() {
            end_group(group_of(&leader));
            // It may have moved itself to another group.
            let _ = leader.kill();
            GROUP.store(0, Ordering::SeqCst);
            let _ = leader.wait();
        }
        for (signal, action) in &self.replaced {
            // SAFETY: `action` came from the system, and no old action is asked for.
            unsafe { libc::sigaction(*signal, action, std::ptr::null_mut()) };
        }
        raise_pending();
    }
}

/// Blocks the ending signals on this thread for as long as this value lives.
/// Threads and programs that it starts meanwhile keep them blocked.
///
/// A handler that runs on another thread does not stop the one that waits for
/// the program. The id of the program could then belong to another process
/// before the handler sends its signal.
pub struct EndingSignalsBlocked {
    before: libc::sigset_t,
}

impl EndingSignalsBlocked {
    pub fn new() -> Self {
        // SAFETY: zeroes are a valid `sigset_t`, and both pointers live through
        // the calls.
        unsafe {
            let mut ending: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut ending);
            for signal in ENDING_SIGNALS {
                libc::sigaddset(&mut ending, signal);
            }
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, &ending, &mut before);
            Self { before }
        }
    }
}

impl Drop for EndingSignalsBlocked {
    fn drop(&mut self) {
        // SAFETY: `before` came from the system, and no old mask is asked for.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.before, std::ptr::null_mut()) };
    }
}

fn group_of(leader: &Child) -> libc::pid_t {
    leader.id() as libc::pid_t
}

fn guard(leader: &Child) {
    GROUP.store(group_of(leader), Ordering::SeqCst);
    raise_pending();
}

fn raise_pending() {
    let signal = PENDING.swap(0, Ordering::SeqCst);
    if signal != 0 {
        // SAFETY: the call has no preconditions.
        unsafe { libc::raise(signal) };
    }
}

fn end_group(group: libc::pid_t) {
    // SAFETY: the call has no preconditions.
    unsafe { libc::kill(-group, libc::SIGKILL) };
}

/// The action that `signal` had before, or `None` when it is ignored and stays so.
fn catch(signal: libc::c_int) -> Option<(libc::c_int, libc::sigaction)> {
    // SAFETY: zeroes are a valid `sigaction`, every pointer lives through its
    // call, and the handler calls only functions that are safe in a handler.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        let known = libc::sigaction(signal, std::ptr::null(), &mut old) == 0;
        if !known || old.sa_sigaction == libc::SIG_IGN {
            return None;
        }
        let mut new: libc::sigaction = std::mem::zeroed();
        new.sa_sigaction = end_group_and_self as *const () as libc::sighandler_t;
        new.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut new.sa_mask);
        (libc::sigaction(signal, &new, std::ptr::null_mut()) == 0).then_some((signal, old))
    }
}

/// `PENDING` is set before `GROUP` is read, and `guard` does the reverse, so one
/// of the two sees the other.
extern "C" fn end_group_and_self(signal: libc::c_int) {
    PENDING.store(signal, Ordering::SeqCst);
    let group = GROUP.load(Ordering::SeqCst);
    if group == 0 {
        return;
    }
    end_group(group);
    // SAFETY: both calls are safe in a handler. The raised signal waits until
    // the handler returns.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static CALLED_WITH: AtomicI32 = AtomicI32::new(0);

    extern "C" fn note(signal: libc::c_int) {
        CALLED_WITH.store(signal, Ordering::SeqCst);
    }

    #[test]
    fn a_signal_before_the_start_reaches_the_handler_of_the_caller_at_the_end() {
        let raise = || {
            // SAFETY: the call has no preconditions.
            assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
        };
        // SAFETY: `note` only stores into an atomic.
        let before =
            unsafe { libc::signal(libc::SIGTERM, note as *const () as libc::sighandler_t) };

        let group = ProcessGroup::new();
        raise();
        let during = CALLED_WITH.load(Ordering::SeqCst);
        drop(group);
        let after = CALLED_WITH.load(Ordering::SeqCst);

        // SAFETY: `before` came from the system.
        unsafe { libc::signal(libc::SIGTERM, before) };
        assert_eq!((during, after), (0, libc::SIGTERM));
    }
}
