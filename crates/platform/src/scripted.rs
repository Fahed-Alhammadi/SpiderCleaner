//! Stand-ins for the outside world, for the tests of the adapter crates: a runner that answers
//! from a script and a clock that a test sets.
//!
//! Compiled into this crate's own tests, and into another crate's tests when that crate names
//! the feature `test-support` in its dev-dependencies. The application never names it.

use crate::ports::{CommandEnd, CommandError, CommandOutput, CommandRunner, CommandSpec};
use spidercleaner_core::{CancelToken, Clock, MutationPermit, PermitScope};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// One call a [`ScriptedRunner`] received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// True for `act`, false for `query`.
    pub changing: bool,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

struct Answer {
    program: PathBuf,
    args: Vec<String>,
    output: CommandOutput,
    /// Used up after one call unless it is a standing answer.
    once: bool,
    used: bool,
}

/// A runner that starts nothing. It answers a command with what the test scripted for exactly
/// that program and those arguments, and records every call. A command without a script is
/// `CommandError::NotScripted`, so a test notices every call it did not expect.
///
/// `act` takes only a `Sandbox` permit: a release build that holds a real-roots permit cannot
/// use a scripted runner in place of the system.
#[derive(Default)]
pub struct ScriptedRunner {
    answers: Mutex<Vec<Answer>>,
    calls: Mutex<Vec<Call>>,
}

impl ScriptedRunner {
    pub fn new() -> Self {
        Self::default()
    }

    /// The text a program prints and exit code 0.
    pub fn ok(stdout: &str) -> CommandOutput {
        Self::exit(0, stdout, "")
    }

    pub fn exit(code: i32, stdout: &str, stderr: &str) -> CommandOutput {
        CommandOutput {
            end: CommandEnd::Exited(code),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            truncated: false,
        }
    }

    /// Answers the next call of this command once. Several answers for one command are given in
    /// the order they were scripted.
    pub fn once(&self, program: &str, args: &[&str], output: CommandOutput) -> &Self {
        self.push(program, args, output, true)
    }

    /// Answers every call of this command, after the `once` answers for it are used up.
    pub fn always(&self, program: &str, args: &[&str], output: CommandOutput) -> &Self {
        self.push(program, args, output, false)
    }

    fn push(&self, program: &str, args: &[&str], output: CommandOutput, once: bool) -> &Self {
        self.answers.lock().expect("script").push(Answer {
            program: PathBuf::from(program),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            output,
            once,
            used: false,
        });
        self
    }

    /// Every call so far, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }

    /// The calls that came through `act`.
    pub fn changing_calls(&self) -> Vec<Call> {
        self.calls().into_iter().filter(|c| c.changing).collect()
    }

    fn answer(&self, spec: &CommandSpec, changing: bool) -> Result<CommandOutput, CommandError> {
        if !spec.program.is_absolute() {
            return Err(CommandError::NotAbsolute);
        }
        self.calls.lock().expect("calls").push(Call {
            changing,
            program: spec.program.clone(),
            args: spec.args.clone(),
            env: spec.env.clone(),
        });
        let mut answers = self.answers.lock().expect("script");
        let fits = |a: &Answer| a.program == spec.program && a.args == spec.args;
        if let Some(answer) = answers.iter_mut().find(|a| a.once && !a.used && fits(a)) {
            answer.used = true;
            return Ok(answer.output.clone());
        }
        answers
            .iter()
            .find(|a| !a.once && fits(a))
            .map(|a| a.output.clone())
            .ok_or(CommandError::NotScripted)
    }
}

impl CommandRunner for ScriptedRunner {
    fn query(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        self.answer(spec, false)
    }

    fn act(
        &self,
        permit: &MutationPermit,
        spec: &CommandSpec,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, CommandError> {
        if permit.scope() != PermitScope::Sandbox {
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
        self.answer(spec, true)
    }
}

/// A clock a test sets. Each reading can also step it forward.
#[derive(Debug, Default)]
pub struct TestClock {
    now_ms: AtomicU64,
    step_ms: AtomicU64,
}

impl TestClock {
    pub fn at(now_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(now_ms),
            step_ms: AtomicU64::new(0),
        }
    }

    /// Every reading from now on moves the clock on by `step_ms` afterwards.
    pub fn stepping(self, step_ms: u64) -> Self {
        self.step_ms.store(step_ms, Ordering::SeqCst);
        self
    }

    pub fn set(&self, now_ms: u64) {
        self.now_ms.store(now_ms, Ordering::SeqCst);
    }

    pub fn advance(&self, by_ms: u64) {
        self.now_ms.fetch_add(by_ms, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now_unix_ms(&self) -> u64 {
        self.now_ms
            .fetch_add(self.step_ms.load(Ordering::SeqCst), Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};

    // A program is named by an absolute path, and what is absolute depends on the system: the
    // scripted runner starts nothing, so any absolute name will do.
    #[cfg(not(windows))]
    const DPKG: &str = "/usr/bin/dpkg-query";
    #[cfg(not(windows))]
    const APT: &str = "/usr/bin/apt-get";
    #[cfg(windows)]
    const DPKG: &str = r"C:\usr\bin\dpkg-query";
    #[cfg(windows)]
    const APT: &str = r"C:\usr\bin\apt-get";

    #[test]
    fn a_scripted_command_answers_in_order_and_everything_is_recorded() {
        let runner = ScriptedRunner::new();
        runner
            .once(DPKG, &["-W"], ScriptedRunner::ok("first"))
            .once(DPKG, &["-W"], ScriptedRunner::ok("second"))
            .always(DPKG, &["-W"], ScriptedRunner::exit(1, "", "gone"));
        let spec = CommandSpec::new(DPKG, ["-W"]);
        assert_eq!(runner.query(&spec).unwrap().stdout_text(), "first");
        assert_eq!(runner.query(&spec).unwrap().stdout_text(), "second");
        assert_eq!(runner.query(&spec).unwrap().end, CommandEnd::Exited(1));
        assert_eq!(runner.query(&spec).unwrap().stderr_text(), "gone");
        assert_eq!(runner.calls().len(), 4);
        assert!(runner.changing_calls().is_empty());
    }

    #[test]
    fn a_command_that_was_not_scripted_is_an_error_and_is_recorded() {
        let runner = ScriptedRunner::new();
        runner.always(DPKG, &["-W"], ScriptedRunner::ok(""));
        let other = CommandSpec::new(DPKG, ["-W", "--extra"]);
        assert_eq!(runner.query(&other), Err(CommandError::NotScripted));
        let relative = CommandSpec::new("dpkg-query", ["-W"]);
        assert_eq!(runner.query(&relative), Err(CommandError::NotAbsolute));
        assert_eq!(runner.calls().len(), 1);
        assert_eq!(runner.calls()[0].args, ["-W", "--extra"]);
    }

    #[test]
    fn a_changing_call_needs_a_sandbox_permit_and_honours_a_cancel_before_the_start() {
        let runner = ScriptedRunner::new();
        runner.always(APT, &["remove"], ScriptedRunner::ok("done"));
        let spec = CommandSpec::new(APT, ["remove"]);
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let cancelled = CancelToken::new();
        cancelled.cancel();
        let out = runner.act(&permit, &spec, &cancelled).unwrap();
        assert_eq!(out.end, CommandEnd::Cancelled);
        assert!(runner.calls().is_empty());
        let out = runner.act(&permit, &spec, &CancelToken::new()).unwrap();
        assert!(out.succeeded());
        assert_eq!(runner.changing_calls().len(), 1);
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn a_scripted_runner_refuses_a_real_roots_permit() {
        let runner = ScriptedRunner::new();
        runner.always(APT, &["remove"], ScriptedRunner::ok("done"));
        let permit = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
            .real_roots_permit()
            .unwrap();
        let spec = CommandSpec::new(APT, ["remove"]);
        assert_eq!(
            runner.act(&permit, &spec, &CancelToken::new()),
            Err(CommandError::PermitMismatch)
        );
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn the_test_clock_is_set_and_steps() {
        let clock = TestClock::at(1_000).stepping(5);
        assert_eq!(clock.now_unix_ms(), 1_000);
        assert_eq!(clock.now_unix_ms(), 1_005);
        clock.advance(100);
        assert_eq!(clock.now_unix_ms(), 1_110);
        clock.set(7);
        assert_eq!(clock.now_unix_ms(), 7);
    }
}
