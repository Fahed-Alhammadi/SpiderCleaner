//! Deny lists as data: what is never offered for uninstalling.
//!
//! Each adapter crate has its own list for its system, in its `deny.rs`. This module holds the
//! form of a rule, the one function that reads a list, and the rules for SpiderCleaner itself,
//! which every system uses. A list is data. Adding a product is a line and a test, not code.
//!
//! A deny list only ever blocks. Nothing is offered because a list does not name it: the
//! adapter's other checks (owner, source, scope) still apply.

use spidercleaner_core::BlockReason;

/// Which text of an application a rule looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyField {
    /// The native identifier: bundle identifier, package name, registry key name, product code.
    Id,
    /// The name shown to the user.
    Name,
    Publisher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyMatch {
    Equals,
    StartsWith,
    Contains,
}

/// One line of a list. `text` is written in lower case. The comparison ignores ASCII case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DenyRule {
    pub field: DenyField,
    pub how: DenyMatch,
    pub text: &'static str,
    pub reason: BlockReason,
}

impl DenyRule {
    pub const fn id(how: DenyMatch, text: &'static str, reason: BlockReason) -> Self {
        Self {
            field: DenyField::Id,
            how,
            text,
            reason,
        }
    }

    pub const fn name(how: DenyMatch, text: &'static str, reason: BlockReason) -> Self {
        Self {
            field: DenyField::Name,
            how,
            text,
            reason,
        }
    }

    pub const fn publisher(how: DenyMatch, text: &'static str, reason: BlockReason) -> Self {
        Self {
            field: DenyField::Publisher,
            how,
            text,
            reason,
        }
    }

    fn hits(&self, id: &str, name: &str, publisher: Option<&str>) -> bool {
        let value = match self.field {
            DenyField::Id => id,
            DenyField::Name => name,
            DenyField::Publisher => match publisher {
                Some(publisher) => publisher,
                None => return false,
            },
        };
        let value = normal_form(value);
        match self.how {
            DenyMatch::Equals => value == self.text,
            DenyMatch::StartsWith => value.starts_with(self.text),
            DenyMatch::Contains => value.contains(self.text),
        }
    }
}

/// The text a rule is compared with: lower case, and every run of white space (the
/// non-breaking space and other Unicode spaces included) as one space, none at the ends. So
/// "Microsoft  Edge" with two spaces is still "microsoft edge".
fn normal_form(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// SpiderCleaner itself, on every system. An adapter always puts these in front of its own list.
/// (The runtime it runs on differs per system and is in the system's own list.)
pub const SELF_RULES: &[DenyRule] = &[
    DenyRule::id(
        DenyMatch::Equals,
        "io.spidercleaner.desktop",
        BlockReason::SelfOrRuntime,
    ),
    DenyRule::id(
        DenyMatch::Equals,
        "io.spidercleaner.desktop.dev",
        BlockReason::SelfOrRuntime,
    ),
    // The Debian package and the key of the Windows installer are named after the product.
    DenyRule::id(
        DenyMatch::Equals,
        "spidercleaner",
        BlockReason::SelfOrRuntime,
    ),
    DenyRule::name(
        DenyMatch::Equals,
        "spidercleaner",
        BlockReason::SelfOrRuntime,
    ),
];

/// Every reason the lists give for one application, each reason once, in the order found.
/// Empty: no list names it.
pub fn denied(
    lists: &[&[DenyRule]],
    id: &str,
    name: &str,
    publisher: Option<&str>,
) -> Vec<BlockReason> {
    let mut reasons = Vec::new();
    for rule in lists.iter().flat_map(|list| list.iter()) {
        if rule.hits(id, name, publisher) && !reasons.contains(&rule.reason) {
            reasons.push(rule.reason);
        }
    }
    reasons
}

/// What every list must be: no text that is empty or only spaces, and all lower case. Each
/// adapter crate tests its list with this. A space at an end is allowed and has a meaning: the
/// rule `"windows "` fits "Windows SDK" and not "WindowsTool".
pub fn well_formed(list: &[DenyRule]) -> bool {
    list.iter()
        .all(|rule| !rule.text.trim().is_empty() && rule.text == rule.text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &[DenyRule] = &[
        DenyRule::id(
            DenyMatch::StartsWith,
            "com.example.shield",
            BlockReason::SecurityProduct,
        ),
        DenyRule::name(DenyMatch::Contains, "runtime", BlockReason::SystemComponent),
        DenyRule::publisher(
            DenyMatch::Equals,
            "example security ltd",
            BlockReason::SecurityProduct,
        ),
    ];

    #[test]
    fn spidercleaner_itself_is_denied_by_identifier_and_by_name() {
        assert!(well_formed(SELF_RULES));
        for (id, name) in [
            ("io.spidercleaner.desktop", "Anything"),
            ("IO.SpiderCleaner.Desktop", "Anything"),
            ("io.spidercleaner.desktop.dev", "Anything"),
            ("spidercleaner", "Anything"),
            ("{11111111-2222-3333-4444-555555555555}", "SpiderCleaner"),
            ("x", " spidercleaner "),
        ] {
            assert_eq!(
                denied(&[SELF_RULES], id, name, None),
                [BlockReason::SelfOrRuntime],
                "{id} {name}"
            );
        }
        // A name that only holds the word is another product.
        assert!(
            denied(
                &[SELF_RULES],
                "com.example.x",
                "SpiderCleaner Helper Pro",
                None
            )
            .is_empty()
        );
        assert!(denied(&[SELF_RULES], "io.spidercleaner.desktop2", "X", None).is_empty());
    }

    #[test]
    fn each_reason_is_given_once_and_every_list_is_read() {
        let hit = denied(
            &[SELF_RULES, LIST],
            "com.example.shield.agent",
            "Shield Runtime",
            Some("Example Security Ltd"),
        );
        assert_eq!(
            hit,
            [BlockReason::SecurityProduct, BlockReason::SystemComponent]
        );
        assert!(denied(&[SELF_RULES, LIST], "com.example.notes", "Notes", None).is_empty());
        // A publisher rule needs a publisher.
        assert!(denied(&[LIST], "a", "b", None).is_empty());
    }

    #[test]
    fn runs_of_white_space_do_not_get_a_name_past_a_rule() {
        let list = [DenyRule::name(
            DenyMatch::Equals,
            "example shield",
            BlockReason::SecurityProduct,
        )];
        for name in [
            "Example Shield",
            "Example  Shield",
            " Example\tShield ",
            "Example\u{a0}Shield",
            "Example \u{2003} Shield",
        ] {
            assert_eq!(
                denied(&[&list], "x", name, None),
                [BlockReason::SecurityProduct],
                "{name:?}"
            );
        }
        assert!(denied(&[&list], "x", "ExampleShield", None).is_empty());
    }

    #[test]
    fn a_list_with_upper_case_or_empty_text_is_not_well_formed() {
        assert!(well_formed(LIST));
        let upper = [DenyRule::id(
            DenyMatch::Equals,
            "Com.Example",
            BlockReason::SystemComponent,
        )];
        let empty = [DenyRule::name(
            DenyMatch::Contains,
            "",
            BlockReason::SystemComponent,
        )];
        let spaces = [DenyRule::name(
            DenyMatch::Contains,
            "  ",
            BlockReason::SystemComponent,
        )];
        assert!(!well_formed(&upper));
        assert!(!well_formed(&empty));
        assert!(!well_formed(&spaces));
        // A space at an end keeps a rule from fitting a longer word.
        let word = [DenyRule::name(
            DenyMatch::StartsWith,
            "windows ",
            BlockReason::SystemComponent,
        )];
        assert!(well_formed(&word));
        assert_eq!(
            denied(&[&word], "x", "Windows SDK", None),
            [BlockReason::SystemComponent]
        );
        assert!(denied(&[&word], "x", "WindowsTool", None).is_empty());
    }
}
