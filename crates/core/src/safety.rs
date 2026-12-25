//! The safety gate between development builds and the user's real system.
//!
//! SpiderCleaner exists to uninstall applications and move their files. A build made for
//! development or testing runs on a machine that has real applications with real data, so such
//! a build must not be able to act on them at all.
//!
//! [`BuildSafety`] gives the answer, and the app refuses to start as a debug build under the
//! released identifier. The gate is enforced by the types and the build, not by remembering to
//! ask:
//!
//! - Every function that changes something takes a [`MutationPermit`]. Only [`BuildSafety`]
//!   makes one, and it has no other constructor.
//! - A permit has a scope. A `Sandbox` permit is given to every build, and it is accepted only
//!   by a root that was opened as a test sandbox. A `RealRoots` permit is given only to a
//!   release build with the released identifier.
//! - The code that opens a real root and the real system adapters are compiled only into
//!   release builds. They are not written yet.

use serde::Serialize;

/// The identifier of the released app. Only a build with exactly this one may act on real roots.
pub const RELEASE_IDENTIFIER: &str = "io.spidercleaner.desktop";

/// The identifier of development runs. It gives them their own data folder and instance lock.
pub const DEV_IDENTIFIER: &str = "io.spidercleaner.desktop.dev";

/// What kind of build is running, and what it is therefore allowed to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildSafety {
    debug_build: bool,
    identifier: String,
}

impl BuildSafety {
    /// For the build this code was compiled into. `identifier` is the app's identifier as it runs.
    pub fn current(identifier: impl Into<String>) -> Self {
        Self::new(cfg!(debug_assertions), identifier)
    }

    /// For a given kind of build. `current` is this with the compiler's own answer. Not public:
    /// other crates get a gate only from `current`, so none can make one that says yes.
    pub(crate) fn new(debug_build: bool, identifier: impl Into<String>) -> Self {
        Self {
            debug_build,
            identifier: identifier.into(),
        }
    }

    pub fn debug_build(&self) -> bool {
        self.debug_build
    }

    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    /// Whether the identifier marks a development run: it ends with `.dev`, in any letter case.
    pub fn dev_identifier(&self) -> bool {
        let id = self.identifier.as_bytes();
        id.len() >= 4 && id[id.len() - 4..].eq_ignore_ascii_case(b".dev")
    }

    /// May this build act on real system roots: real applications and real user folders?
    ///
    /// Never in a debug build, and never with a development identifier. The gate fails closed:
    /// a release build is allowed only with exactly [`RELEASE_IDENTIFIER`], so a build with an
    /// unexpected or misspelt identifier is treated like a development build.
    pub fn may_act_on_real_roots(&self) -> bool {
        !self.debug_build && !self.dev_identifier() && self.identifier == RELEASE_IDENTIFIER
    }

    /// The permit every build gets. It is accepted only by a root that was opened as a sandbox:
    /// a made-up system in a test folder.
    pub fn sandbox_permit(&self) -> MutationPermit {
        MutationPermit {
            scope: PermitScope::Sandbox,
        }
    }

    /// The permit for real applications and real user folders. Only when
    /// [`may_act_on_real_roots`](Self::may_act_on_real_roots) is true: a release build with
    /// exactly the released identifier.
    pub fn real_roots_permit(&self) -> Result<MutationPermit, SafetyError> {
        if self.may_act_on_real_roots() {
            Ok(MutationPermit {
                scope: PermitScope::RealRoots,
            })
        } else {
            Err(SafetyError::RealRootsRefused)
        }
    }

    /// Whether this build must refuse to start: a debug build that does not carry a development
    /// identifier would share the data folder and the instance lock of an installed app.
    pub fn must_not_start(&self) -> bool {
        self.debug_build && !self.dev_identifier()
    }
}

/// What a permit allows changes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermitScope {
    /// Only a root opened as a test sandbox.
    Sandbox,
    /// Real applications and real user folders.
    RealRoots,
}

/// Proof that a change is allowed. Every function that changes something asks for one.
///
/// It has no public constructor, cannot be copied or cloned, has no default and cannot be read
/// from JSON. Only [`BuildSafety`] makes one.
///
/// ```compile_fail
/// let permit = spidercleaner_core::MutationPermit { scope: spidercleaner_core::PermitScope::RealRoots };
/// ```
///
/// ```compile_fail
/// let gate = spidercleaner_core::BuildSafety::current("io.spidercleaner.desktop.dev");
/// let permit = gate.sandbox_permit();
/// let copy = permit.clone();
/// ```
///
/// ```compile_fail
/// let permit: spidercleaner_core::MutationPermit = Default::default();
/// ```
///
/// A gate that says yes cannot be made by hand either:
///
/// ```compile_fail
/// let gate = spidercleaner_core::BuildSafety::new(false, "io.spidercleaner.desktop");
/// ```
#[derive(Debug)]
pub struct MutationPermit {
    scope: PermitScope,
}

impl MutationPermit {
    pub fn scope(&self) -> PermitScope {
        self.scope
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SafetyError {
    #[error("this build may not act on real applications or folders")]
    RealRootsRefused,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_build_gets_a_sandbox_permit_and_only_that_scope() {
        for debug in [true, false] {
            for identifier in [RELEASE_IDENTIFIER, DEV_IDENTIFIER, "", "anything"] {
                let permit = BuildSafety::new(debug, identifier).sandbox_permit();
                assert_eq!(permit.scope(), PermitScope::Sandbox);
            }
        }
    }

    #[test]
    fn a_real_roots_permit_needs_a_release_build_with_the_release_identifier() {
        let permit = BuildSafety::new(false, RELEASE_IDENTIFIER)
            .real_roots_permit()
            .unwrap();
        assert_eq!(permit.scope(), PermitScope::RealRoots);
    }

    #[test]
    fn a_debug_build_never_gets_a_real_roots_permit() {
        for identifier in [RELEASE_IDENTIFIER, DEV_IDENTIFIER, "", "anything"] {
            let refused = BuildSafety::new(true, identifier).real_roots_permit();
            assert_eq!(
                refused.unwrap_err(),
                SafetyError::RealRootsRefused,
                "{identifier:?}"
            );
        }
    }

    #[test]
    fn a_wrong_identifier_never_gets_a_real_roots_permit() {
        for identifier in [
            DEV_IDENTIFIER,
            "io.spidercleaner.desktop.DEV",
            "",
            "dev",
            "io.spidercleaner.desktop.dev2",
            "io.spidercleaner.desktop.demo",
            "io.spidercleaner.desktop ",
            "IO.SPIDERCLEANER.DESKTOP",
            "io.spidercleaner",
        ] {
            let refused = BuildSafety::new(false, identifier).real_roots_permit();
            assert_eq!(
                refused.unwrap_err(),
                SafetyError::RealRootsRefused,
                "{identifier:?}"
            );
        }
    }

    #[test]
    fn the_running_build_gets_a_real_roots_permit_only_as_a_release_build() {
        let got = BuildSafety::current(RELEASE_IDENTIFIER).real_roots_permit();
        assert_eq!(got.is_ok(), !cfg!(debug_assertions));
        assert!(
            BuildSafety::current(DEV_IDENTIFIER)
                .real_roots_permit()
                .is_err()
        );
    }

    #[test]
    fn only_a_release_build_with_the_release_identifier_may_act() {
        assert!(BuildSafety::new(false, RELEASE_IDENTIFIER).may_act_on_real_roots());
    }

    #[test]
    fn a_debug_build_may_never_act() {
        for identifier in [RELEASE_IDENTIFIER, DEV_IDENTIFIER, "", "anything"] {
            assert!(
                !BuildSafety::new(true, identifier).may_act_on_real_roots(),
                "{identifier:?}"
            );
        }
    }

    #[test]
    fn a_dev_identifier_may_never_act() {
        for identifier in [
            DEV_IDENTIFIER,
            "io.spidercleaner.desktop.DEV",
            "io.spidercleaner.desktop.Dev",
            "other.dev",
            ".dev",
        ] {
            let safety = BuildSafety::new(false, identifier);
            assert!(safety.dev_identifier(), "{identifier:?}");
            assert!(!safety.may_act_on_real_roots(), "{identifier:?}");
        }
    }

    #[test]
    fn an_unexpected_identifier_may_never_act() {
        for identifier in [
            "",
            "dev",
            "io.spidercleaner.desktop.dev2",
            "io.spidercleaner.desktop.demo",
            "io.spidercleaner.desktop ",
            "IO.SPIDERCLEANER.DESKTOP",
            "io.spidercleaner",
        ] {
            assert!(
                !BuildSafety::new(false, identifier).may_act_on_real_roots(),
                "{identifier:?}"
            );
        }
    }

    #[test]
    fn the_two_identifiers_differ_only_by_the_dev_ending() {
        assert_eq!(DEV_IDENTIFIER, format!("{RELEASE_IDENTIFIER}.dev"));
        assert!(BuildSafety::new(false, DEV_IDENTIFIER).dev_identifier());
        assert!(!BuildSafety::new(false, RELEASE_IDENTIFIER).dev_identifier());
    }

    #[test]
    fn current_follows_the_compiler() {
        let safety = BuildSafety::current(RELEASE_IDENTIFIER);
        assert_eq!(safety.debug_build(), cfg!(debug_assertions));
        assert_eq!(safety.may_act_on_real_roots(), !cfg!(debug_assertions));
        // Whatever the build kind, a development identifier is refused.
        assert!(!BuildSafety::current(DEV_IDENTIFIER).may_act_on_real_roots());
    }

    #[test]
    fn a_debug_build_starts_only_with_a_dev_identifier() {
        assert!(BuildSafety::new(true, RELEASE_IDENTIFIER).must_not_start());
        assert!(BuildSafety::new(true, "").must_not_start());
        assert!(!BuildSafety::new(true, DEV_IDENTIFIER).must_not_start());
        assert!(!BuildSafety::new(false, RELEASE_IDENTIFIER).must_not_start());
        assert!(!BuildSafety::new(false, DEV_IDENTIFIER).must_not_start());
    }
}
