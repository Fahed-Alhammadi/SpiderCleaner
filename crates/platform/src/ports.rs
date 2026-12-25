//! What an adapter for a real system needs from outside itself: a way to run a program of the
//! system and read what it printed.
//!
//! The adapters are written as logic over these traits and over opened roots
//! ([`FsRoot`](spidercleaner_fsops::FsRoot)). A test passes a scripted runner and a sandbox
//! root, so the logic runs in a debug build without touching the system. The implementations
//! that really start a program live in `spidercleaner_platform::system` and in the `real`
//! module of each adapter crate. Those exist in release builds only.
//!
//! The clock is [`spidercleaner_core::Clock`].

use spidercleaner_core::{CancelToken, MutationPermit};
use std::path::PathBuf;

/// One program to start, with everything it gets.
///
/// The program is named by a fixed absolute path that the adapter chose. Nothing is looked up
/// in `PATH`, nothing goes through a shell, and the child gets exactly `env`: it inherits no
/// variable of this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// How long to wait, in milliseconds. `None`: as long as it takes.
    pub timeout_ms: Option<u64>,
    /// The most bytes kept of each of the two outputs. More is read and dropped.
    pub max_output_bytes: u64,
}

impl CommandSpec {
    pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
    pub const DEFAULT_MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

    /// A command with the defaults: the environment `LC_ALL=C` and nothing else (so the output
    /// is in the form a parser expects), 30 seconds, 4 MiB per output.
    pub fn new<P, I, S>(program: P, args: I) -> Self
    where
        P: Into<PathBuf>,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: vec![("LC_ALL".to_owned(), "C".to_owned())],
            timeout_ms: Some(Self::DEFAULT_TIMEOUT_MS),
            max_output_bytes: Self::DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    pub fn env(mut self, name: &str, value: &str) -> Self {
        self.env.retain(|(n, _)| n != name);
        self.env.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn timeout_ms(mut self, timeout_ms: Option<u64>) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn max_output_bytes(mut self, max: u64) -> Self {
        self.max_output_bytes = max;
        self
    }
}

/// How a started program ended, as far as the runner saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEnd {
    Exited(i32),
    /// Ended without an exit code (killed by a signal).
    Signalled,
    /// The time ran out. A reading command was stopped. A changing command was **not** stopped:
    /// it may still be running, and only a new look at the system says what it did.
    TimedOut,
    /// The cancel request was seen before the program started. Nothing was started.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub end: CommandEnd,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// True when an output was longer than `max_output_bytes`.
    pub truncated: bool,
}

impl CommandOutput {
    pub fn succeeded(&self) -> bool {
        self.end == CommandEnd::Exited(0)
    }

    /// The standard output as text. Bytes that are not UTF-8 become the replacement character.
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("the program is not named by an absolute path")]
    NotAbsolute,
    #[error("the program is not there")]
    NotFound,
    #[error("the program may not be started")]
    PermissionDenied,
    #[error("this permit does not fit this runner")]
    PermitMismatch,
    #[error("the program could not be started: {0}")]
    Spawn(std::io::ErrorKind),
    /// A scripted runner was asked for a command its test did not script.
    #[error("no answer is scripted for this command")]
    NotScripted,
}

/// Starts programs of the system. Two doors, so that a reading call can never change anything
/// by mistake and a changing call always shows its proof.
pub trait CommandRunner: Send + Sync {
    /// Runs a program that only reads (a list, a status, a simulation). The adapter that calls
    /// this vouches that the command changes nothing. When the time runs out the program is
    /// stopped.
    fn query(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError>;

    /// Runs a program that changes the system (an uninstaller). It needs the permit, and the
    /// permit must fit the runner: a runner for the real system takes only a `RealRoots`
    /// permit, a scripted one only a `Sandbox` permit.
    ///
    /// `cancel` is read once, before the program starts. A started program is never stopped by
    /// the runner, not by a cancel and not when the time runs out: a half-finished uninstall is
    /// worse than a slow one.
    fn act(
        &self,
        permit: &MutationPermit,
        spec: &CommandSpec,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, CommandError>;
}

/// Why a question to the system got no answer. An adapter turns this into an incomplete
/// inventory or into "could not be read". It never turns it into "nothing is there".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    /// The tool or interface does not exist on this machine (no Flatpak installed, for example).
    /// This is an answer: there is nothing of that kind.
    #[error("not present on this system")]
    NotPresent,
    #[error("the system refused the read")]
    PermissionDenied,
    #[error("the answer could not be understood: {0}")]
    BadAnswer(String),
    #[error("the question failed: {0}")]
    Failed(String),
    #[error("not implemented yet")]
    NotImplemented,
}

impl From<CommandError> for QueryError {
    fn from(e: CommandError) -> Self {
        match e {
            CommandError::NotFound => QueryError::NotPresent,
            CommandError::PermissionDenied => QueryError::PermissionDenied,
            other => QueryError::Failed(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_command_inherits_nothing_and_has_limits() {
        let spec = CommandSpec::new("/usr/bin/dpkg-query", ["-W"]);
        assert_eq!(spec.env, [("LC_ALL".to_owned(), "C".to_owned())]);
        assert_eq!(spec.timeout_ms, Some(30_000));
        assert_eq!(spec.max_output_bytes, 4 * 1024 * 1024);
        let spec = spec.env("LC_ALL", "C.UTF-8").env("HOME", "/nonexistent");
        assert_eq!(spec.env.len(), 2);
        assert_eq!(spec.env[0], ("LC_ALL".to_owned(), "C.UTF-8".to_owned()));
        assert_eq!(spec.timeout_ms(None).timeout_ms, None);
    }

    #[test]
    fn only_exit_code_zero_is_a_success() {
        let out = |end| CommandOutput {
            end,
            stdout: b"a\xff".to_vec(),
            stderr: Vec::new(),
            truncated: false,
        };
        assert!(out(CommandEnd::Exited(0)).succeeded());
        for end in [
            CommandEnd::Exited(1),
            CommandEnd::Signalled,
            CommandEnd::TimedOut,
            CommandEnd::Cancelled,
        ] {
            assert!(!out(end).succeeded(), "{end:?}");
        }
        assert_eq!(out(CommandEnd::Exited(0)).stdout_text(), "a\u{fffd}");
    }

    #[test]
    fn a_missing_tool_is_an_answer_and_a_refusal_is_not() {
        assert_eq!(
            QueryError::from(CommandError::NotFound),
            QueryError::NotPresent
        );
        assert_eq!(
            QueryError::from(CommandError::PermissionDenied),
            QueryError::PermissionDenied
        );
        assert!(matches!(
            QueryError::from(CommandError::NotScripted),
            QueryError::Failed(_)
        ));
    }
}
