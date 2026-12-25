//! The binding to the real system that every adapter shares. **Release builds only.**
//!
//! The module is declared with `#[cfg(not(debug_assertions))]` in `lib.rs`, so nothing here can
//! be part of a debug build, and a debug build cannot name it. What is here:
//!
//! - [`KINDS`]: the kinds of adapter a release build contains.
//! - [`SystemClock`]: the time of the machine.
//! - [`RealCommandRunner`]: starts real programs. It can be made only with a `RealRoots`
//!   permit, which only a release build with the released identifier gets.
//!
//! The binding of one system (the Trash interface of macOS, the registry of Windows, the fixed
//! tool paths of Linux) lives in the `real` module of that system's adapter crate, under the
//! same rule. The logic of an adapter is not here and not there: it is plain code over the
//! traits of [`crate::ports`], tested in debug builds against scripts and sandbox folders.
//!
//! Rules for everything under this rule:
//!
//! - Its tests exist only in a release test build. They never run on a developer's own
//!   computer: test machines, throwaway containers and hosted runners only.
//! - [`KINDS`] names `AdapterKind::System` since the three adapters can list applications.

use crate::ports::{CommandEnd, CommandError, CommandOutput, CommandRunner, CommandSpec};
use crate::{AdapterKind, PlatformError};
use spidercleaner_core::{CancelToken, Clock, MutationPermit, PermitScope};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What a release build contains: the fixture adapter and the adapters for real systems
/// (`spidercleaner-adapter-macos`, `-linux`, `-windows`). Having the code is not having the
/// right: an adapter for a real system opens only with a `RealRoots` permit.
pub const KINDS: &[AdapterKind] = &[AdapterKind::Fixture, AdapterKind::System];

/// The time of the machine.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
}

/// Starts real programs of the system, by absolute path, without a shell and with an
/// environment that holds only what the command names.
#[derive(Debug)]
pub struct RealCommandRunner {
    _private: (),
}

/// How long the outputs are still read after the program itself has ended. A program that left
/// a child behind which keeps the output open would otherwise hold the runner for ever.
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(25);

impl RealCommandRunner {
    /// Only with a `RealRoots` permit: `PermitMismatch` for a sandbox permit. So even a release
    /// build gets no real runner under any identifier but the released one.
    pub fn new(permit: &MutationPermit) -> Result<Self, PlatformError> {
        match permit.scope() {
            PermitScope::RealRoots => Ok(Self { _private: () }),
            PermitScope::Sandbox => Err(PlatformError::PermitMismatch),
        }
    }

    fn run(spec: &CommandSpec, changing: bool) -> Result<CommandOutput, CommandError> {
        if !spec.program.is_absolute() {
            return Err(CommandError::NotAbsolute);
        }
        let mut child = Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(spec.env.iter().map(|(n, v)| (n.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => CommandError::NotFound,
                std::io::ErrorKind::PermissionDenied => CommandError::PermissionDenied,
                kind => CommandError::Spawn(kind),
            })?;
        let stdout = Collector::start(child.stdout.take(), spec.max_output_bytes);
        let stderr = Collector::start(child.stderr.take(), spec.max_output_bytes);
        let end = Self::wait(&mut child, spec.timeout_ms, changing);
        // A changing program that is still running keeps its outputs. They are not waited for.
        let drain = if end == CommandEnd::TimedOut && changing {
            Duration::ZERO
        } else {
            DRAIN_AFTER_EXIT
        };
        let deadline = Instant::now() + drain;
        let (stdout, cut_out) = stdout.finish(deadline);
        let (stderr, cut_err) = stderr.finish(deadline);
        Ok(CommandOutput {
            end,
            stdout,
            stderr,
            truncated: cut_out || cut_err,
        })
    }

    fn wait(child: &mut Child, timeout_ms: Option<u64>, changing: bool) -> CommandEnd {
        let deadline = timeout_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return status
                        .code()
                        .map_or(CommandEnd::Signalled, CommandEnd::Exited);
                }
                Ok(None) => {}
                // The state of the child cannot be read. Say so as "no exit code".
                Err(_) => return CommandEnd::Signalled,
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                if !changing {
                    // A reading program is stopped. Errors mean it has just ended by itself.
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return CommandEnd::TimedOut;
            }
            std::thread::sleep(POLL);
        }
    }
}

impl CommandRunner for RealCommandRunner {
    fn query(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        Self::run(spec, false)
    }

    fn act(
        &self,
        permit: &MutationPermit,
        spec: &CommandSpec,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, CommandError> {
        if permit.scope() != PermitScope::RealRoots {
            return Err(CommandError::PermitMismatch);
        }
        if cancel.is_cancelled() {
            return Ok(CommandOutput {
                end: CommandEnd::Cancelled,
                stdout: Vec::new(),
                stderr: Vec::new(),
                truncated: false,
            });
        }
        Self::run(spec, true)
    }
}

/// Reads one output of a child on its own thread, keeps the first `max` bytes and drops the
/// rest, so the child never blocks on a full pipe.
struct Collector {
    shared: Arc<Mutex<Collected>>,
}

#[derive(Default)]
struct Collected {
    bytes: Vec<u8>,
    truncated: bool,
    done: bool,
}

impl Collector {
    fn start<R: Read + Send + 'static>(source: Option<R>, max: u64) -> Self {
        let shared = Arc::new(Mutex::new(Collected::default()));
        let Some(mut source) = source else {
            if let Ok(mut state) = shared.lock() {
                state.done = true;
            }
            return Self { shared };
        };
        let writer = Arc::clone(&shared);
        let max = usize::try_from(max).unwrap_or(usize::MAX);
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                let read = match source.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => read,
                };
                let Ok(mut state) = writer.lock() else { break };
                let room = max.saturating_sub(state.bytes.len());
                let keep = read.min(room);
                state.bytes.extend_from_slice(&buffer[..keep]);
                if keep < read {
                    state.truncated = true;
                }
            }
            if let Ok(mut state) = writer.lock() {
                state.done = true;
            }
        });
        Self { shared }
    }

    /// What was read until the output closed or `deadline` passed.
    fn finish(self, deadline: Instant) -> (Vec<u8>, bool) {
        loop {
            if let Ok(mut state) = self.shared.lock() {
                if state.done || Instant::now() >= deadline {
                    return (std::mem::take(&mut state.bytes), state.truncated);
                }
            } else {
                return (Vec::new(), false);
            }
            std::thread::sleep(POLL);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    //! Release test builds only (the whole module is). They start `/bin/sh` with harmless
    //! scripts. Run them on a test machine or in a container.

    use super::*;
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, RELEASE_IDENTIFIER};

    fn real_permit() -> MutationPermit {
        BuildSafety::current(RELEASE_IDENTIFIER)
            .real_roots_permit()
            .expect("a release build with the released identifier")
    }

    fn sh(script: &str) -> CommandSpec {
        CommandSpec::new("/bin/sh", ["-c", script])
    }

    #[test]
    fn a_real_runner_needs_a_real_roots_permit() {
        let sandbox = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        assert_eq!(
            RealCommandRunner::new(&sandbox).unwrap_err(),
            PlatformError::PermitMismatch
        );
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        assert_eq!(
            runner.act(&sandbox, &sh("exit 0"), &CancelToken::new()),
            Err(CommandError::PermitMismatch)
        );
    }

    #[test]
    fn output_exit_code_and_a_clean_environment() {
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        let out = runner
            .query(&sh("printf out; printf err >&2; exit 3"))
            .unwrap();
        assert_eq!(out.end, CommandEnd::Exited(3));
        assert_eq!(out.stdout, b"out");
        assert_eq!(out.stderr, b"err");
        assert!(!out.truncated);
        // The child sees only what the command names: no HOME, no PATH of this process.
        let env = runner
            .query(&CommandSpec::new("/usr/bin/env", Vec::<String>::new()).env("ONLY", "this"))
            .unwrap();
        let mut lines: Vec<_> = env.stdout_text().lines().map(str::to_owned).collect();
        lines.sort();
        assert_eq!(lines, ["LC_ALL=C", "ONLY=this"]);
    }

    #[test]
    fn a_relative_or_missing_program_is_refused() {
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        assert_eq!(
            runner.query(&CommandSpec::new("sh", ["-c", "exit 0"])),
            Err(CommandError::NotAbsolute)
        );
        assert_eq!(
            runner.query(&CommandSpec::new("/nonexistent/tool", ["x"])),
            Err(CommandError::NotFound)
        );
    }

    #[test]
    fn long_output_is_cut_and_the_program_still_ends() {
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        let spec = sh("i=0; while [ $i -lt 20000 ]; do printf 0123456789; i=$((i+1)); done")
            .max_output_bytes(1000);
        let out = runner.query(&spec).unwrap();
        assert_eq!(out.end, CommandEnd::Exited(0));
        assert_eq!(out.stdout.len(), 1000);
        assert!(out.truncated);
    }

    #[test]
    fn a_reading_program_is_stopped_when_its_time_runs_out() {
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        let started = Instant::now();
        let out = runner
            .query(&sh("exec sleep 30").timeout_ms(Some(200)))
            .unwrap();
        assert_eq!(out.end, CommandEnd::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_changing_program_is_never_stopped_and_a_cancel_before_the_start_starts_nothing() {
        let runner = RealCommandRunner::new(&real_permit()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let mark = tmp.path().join("done");
        let script = format!("sleep 1; : > '{}'", mark.display());
        let out = runner
            .act(
                &real_permit(),
                &sh(&script).timeout_ms(Some(100)),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(out.end, CommandEnd::TimedOut);
        // It was left running and finishes by itself.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !mark.exists() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        assert!(mark.exists());

        let never = tmp.path().join("never");
        let cancel = CancelToken::new();
        cancel.cancel();
        let script = format!(": > '{}'", never.display());
        let out = runner.act(&real_permit(), &sh(&script), &cancel).unwrap();
        assert_eq!(out.end, CommandEnd::Cancelled);
        assert!(!never.exists());
    }

    #[test]
    fn the_clock_is_after_2026() {
        assert!(SystemClock.now_unix_ms() > 1_780_000_000_000);
    }
}
