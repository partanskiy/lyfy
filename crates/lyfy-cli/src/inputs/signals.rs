use anyhow::{Context, Result};
use signal_hook::{
    iterator::{SignalsInfo, exfiltrator::WithOrigin},
    low_level::{emulate_default_handler, siginfo::Cause},
};
use std::{
    fmt, io,
    os::unix::process::ExitStatusExt,
    process::{Command, ExitCode, ExitStatus},
    sync::{Arc, Mutex},
    thread,
};

struct Delegation {
    pid: libc::pid_t,
    interrupted: Option<i32>,
}

struct State {
    delegation: Option<Delegation>,
    cleanup: Vec<Box<dyn FnOnce() + Send>>,
    exiting: Option<i32>,
}

static STATE: Mutex<State> = Mutex::new(State {
    delegation: None,
    cleanup: Vec::new(),
    exiting: None,
});

#[derive(Debug)]
pub struct Interrupted(i32);

impl fmt::Display for Interrupted {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "interrupted by signal {}", self.0)
    }
}

impl std::error::Error for Interrupted {}

impl Interrupted {
    pub fn exit(&self) -> ExitCode {
        ExitCode::from(exit_status(self.0) as u8)
    }
}

pub fn install() -> io::Result<()> {
    let mut signals = SignalsInfo::with_exfiltrator(
        [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT],
        WithOrigin::default(),
    )?;
    thread::Builder::new()
        .name("lyfy-signals".into())
        .spawn(move || {
            for origin in signals.forever() {
                let cleanup = {
                    let mut state = STATE.lock().unwrap();
                    if let Some(delegation) = state.delegation.as_mut() {
                        delegation.interrupted.get_or_insert(origin.signal);
                        // The terminal already delivers kernel signals to the
                        // foreground group. Forward signals sent to the caller.
                        if origin.cause != Cause::Kernel {
                            // SAFETY: the positive PID cannot be reaped while
                            // this lock is held.
                            unsafe { libc::kill(delegation.pid, origin.signal) };
                        }
                        continue;
                    }
                    state.exiting = Some(origin.signal);
                    std::mem::take(&mut state.cleanup)
                };
                for clear in cleanup.into_iter().rev() {
                    clear();
                }
                std::process::exit(exit_status(origin.signal));
            }
        })?;
    Ok(())
}

fn exit_status(signal: i32) -> i32 {
    let _ = emulate_default_handler(signal);
    128 + signal
}

pub(super) fn clear_progress_on_exit(clear: impl FnOnce() + Send + 'static) {
    STATE.lock().unwrap().cleanup.push(Box::new(clear));
}

pub(super) fn report_file(
    parent: &std::path::Path,
) -> Result<Arc<Mutex<Option<tempfile::NamedTempFile>>>> {
    let mut state = STATE.lock().unwrap();
    if let Some(signal) = state.exiting {
        return Err(Interrupted(signal).into());
    }
    let file = tempfile::NamedTempFile::new_in(parent).context("create private report file")?;
    let file = Arc::new(Mutex::new(Some(file)));
    let cleanup = Arc::downgrade(&file);
    state.cleanup.push(Box::new(move || {
        if let Some(file) = cleanup.upgrade() {
            file.lock().unwrap().take();
        }
    }));
    Ok(file)
}

pub(super) fn wait(command: &mut Command, launch_error: &'static str) -> Result<ExitStatus> {
    let mut child = {
        let mut state = STATE.lock().unwrap();
        if let Some(signal) = state.exiting {
            return Err(Interrupted(signal).into());
        }
        let child = command.spawn().context(launch_error)?;
        state.delegation = Some(Delegation {
            pid: child.id() as libc::pid_t,
            interrupted: None,
        });
        child
    };

    // Wait without reaping, so forwarding cannot target a recycled PID.
    // SAFETY: waitid fills this valid siginfo buffer on success.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let ready = loop {
        // SAFETY: child is ours and info points to writable memory.
        if unsafe {
            libc::waitid(
                libc::P_PID,
                child.id(),
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        } == 0
        {
            break Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            break Err(error);
        }
    };

    let mut state = STATE.lock().unwrap();
    let interrupted = state.delegation.take().unwrap().interrupted;
    ready.context("cannot wait for the delegated command")?;
    let status = child.wait().context("cannot reap the delegated command")?;
    if let Some(signal) = interrupted.or_else(|| status.signal()) {
        return Err(Interrupted(signal).into());
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn delegated_termination_is_distinct_from_an_ordinary_error_exit() {
        let label = "start test worker";
        let status = wait(Command::new("/usr/bin/sh").args(["-c", "exit 2"]), label).unwrap();
        assert_eq!(status.code(), Some(2));

        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            let mut worker = Command::new("/usr/bin/true");
            // SAFETY: the child only invokes async-signal-safe functions.
            unsafe {
                worker.pre_exec(move || {
                    let limits = libc::rlimit {
                        rlim_cur: 0,
                        rlim_max: 0,
                    };
                    libc::setrlimit(libc::RLIMIT_CORE, &limits);
                    emulate_default_handler(signal)
                });
            }
            let error = wait(&mut worker, label).unwrap_err();
            assert_eq!(error.downcast_ref::<Interrupted>().unwrap().0, signal);
        }
    }
}
