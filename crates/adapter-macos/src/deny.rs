//! What is never offered for uninstalling on macOS, as data. The rules for SpiderCleaner itself
//! are `spidercleaner_platform::deny::SELF_RULES` and always come first.
//!
//! The list is a second barrier. The first is structural: only a bundle that the user owns, in
//! one of the two Applications folders, without an App Store receipt and without a package
//! receipt, is offered at all. Apple's own applications live on the sealed system volume or
//! belong to root and are read-only for that reason alone.

use spidercleaner_core::BlockReason;
use spidercleaner_platform::deny::{DenyMatch, DenyRule};

pub const MACOS_RULES: &[DenyRule] = &[
    // Apple's own applications, wherever a copy of one lies.
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.apple.",
        BlockReason::SystemComponent,
    ),
    // Security products: uninstalling one by moving its bundle leaves its system extension and
    // its daemons behind and can leave the machine unprotected or unable to start it again.
    // Their own uninstallers are the only right way. The list is short on purpose and grows by
    // one line and one test at a time.
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.crowdstrike.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.sentinelone.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.microsoft.wdav",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.malwarebytes.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.sophos.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.bitdefender.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.eset.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.kaspersky.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "com.objective-see.",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "at.obdev.littlesnitch",
        BlockReason::SecurityProduct,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_platform::deny::{SELF_RULES, denied, well_formed};

    #[test]
    fn the_list_is_well_formed() {
        assert!(well_formed(MACOS_RULES));
    }

    #[test]
    fn spidercleaner_apple_and_security_products_are_denied() {
        let lists = [SELF_RULES, MACOS_RULES];
        assert_eq!(
            denied(&lists, "io.spidercleaner.desktop", "SpiderCleaner", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "com.apple.Safari", "Safari", Some("Apple")),
            [BlockReason::SystemComponent]
        );
        assert_eq!(
            denied(&lists, "com.crowdstrike.falcon.App", "Falcon", None),
            [BlockReason::SecurityProduct]
        );
        assert!(denied(&lists, "com.example.lumavane.notes", "Lumavane Notes", None).is_empty());
        // An identifier that only looks like Apple's is not Apple's.
        assert!(denied(&lists, "com.applesauce.editor", "Editor", None).is_empty());
    }
}
