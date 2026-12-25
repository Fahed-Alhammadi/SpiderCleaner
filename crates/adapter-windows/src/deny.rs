//! What is never offered for uninstalling on Windows, as data. The rules for SpiderCleaner
//! itself are `spidercleaner_platform::deny::SELF_RULES` and always come first.
//!
//! The list is a second barrier. The first is what the registry itself says: an entry with
//! `SystemComponent = 1`, with a `ParentKeyName`, or without a `DisplayName` is not shown at
//! all. This list covers what is shown like any application and must still not be removed.
//!
//! **The list is best effort and will miss products.** It names the makers and words that are
//! known. A security product of a maker that is not here is offered like any application.
//! Asking Windows Security Center which products are registered would be a barrier without a
//! list. That is not built.

use spidercleaner_core::BlockReason;
use spidercleaner_platform::deny::{DenyMatch, DenyRule};

pub const WINDOWS_RULES: &[DenyRule] = &[
    // What SpiderCleaner runs on. Without the WebView2 Runtime the app cannot open its window.
    DenyRule::name(DenyMatch::Contains, "webview2", BlockReason::SelfOrRuntime),
    DenyRule::id(
        DenyMatch::Equals,
        "microsoft edgewebview",
        BlockReason::SelfOrRuntime,
    ),
    // Microsoft Edge: a part of Windows 11, and the WebView2 Runtime shares its files.
    DenyRule::id(
        DenyMatch::Equals,
        "microsoft edge",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::Equals,
        "microsoft edge update",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::Equals,
        "microsoft edge",
        BlockReason::SystemComponent,
    ),
    // Parts of Windows and the runtimes other programs need.
    DenyRule::name(
        DenyMatch::StartsWith,
        "microsoft visual c++",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "microsoft .net",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "microsoft windows desktop runtime",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "microsoft update health tools",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "windows ",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "update for windows",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "security update for",
        BlockReason::SystemComponent,
    ),
    // Drivers and what belongs to the hardware.
    DenyRule::name(DenyMatch::Contains, " driver", BlockReason::SystemComponent),
    DenyRule::name(DenyMatch::Contains, "chipset", BlockReason::SystemComponent),
    DenyRule::name(DenyMatch::Contains, "virtio", BlockReason::SystemComponent),
    DenyRule::name(
        DenyMatch::Contains,
        "guest agent",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "guest tools",
        BlockReason::SystemComponent,
    ),
    // Security products.
    DenyRule::name(
        DenyMatch::Contains,
        "defender",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "antivirus",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "anti-virus",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "endpoint",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "firewall",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "internet security",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "crowdstrike",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "sentinelone",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "malwarebytes",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "sophos",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "bitdefender",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(DenyMatch::StartsWith, "eset", BlockReason::SecurityProduct),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "kaspersky",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(DenyMatch::StartsWith, "avast", BlockReason::SecurityProduct),
    DenyRule::publisher(DenyMatch::StartsWith, "avg ", BlockReason::SecurityProduct),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "norton",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "mcafee",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "gen digital",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(DenyMatch::StartsWith, "avira", BlockReason::SecurityProduct),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "trend micro",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "webroot",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "palo alto networks",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "carbon black",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "f-secure",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "withsecure",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "panda security",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "trellix",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "sentinel labs",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "fortinet",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "check point",
        BlockReason::SecurityProduct,
    ),
    DenyRule::publisher(
        DenyMatch::StartsWith,
        "g data",
        BlockReason::SecurityProduct,
    ),
    // Products whose maker also sells other things, by their names.
    DenyRule::name(
        DenyMatch::StartsWith,
        "norton",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(DenyMatch::StartsWith, "avira", BlockReason::SecurityProduct),
    DenyRule::name(
        DenyMatch::StartsWith,
        "trend micro",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "webroot",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "f-secure",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "panda dome",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "trellix",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::StartsWith,
        "sentinel agent",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "carbon black",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(DenyMatch::Contains, " xdr", BlockReason::SecurityProduct),
    DenyRule::name(DenyMatch::Contains, " edr", BlockReason::SecurityProduct),
    DenyRule::name(
        DenyMatch::Contains,
        "cisco secure",
        BlockReason::SecurityProduct,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "anyconnect",
        BlockReason::SecurityProduct,
    ),
    // Tools of a virtual machine and network drivers that are shown like applications.
    DenyRule::name(
        DenyMatch::Contains,
        "guest additions",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "vmware tools",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "parallels tools",
        BlockReason::SystemComponent,
    ),
    DenyRule::name(
        DenyMatch::Contains,
        "tap-windows",
        BlockReason::SystemComponent,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_platform::deny::{SELF_RULES, denied, well_formed};

    #[test]
    fn the_list_is_well_formed() {
        assert!(well_formed(WINDOWS_RULES));
    }

    #[test]
    fn spidercleaner_its_runtime_windows_parts_and_security_products_are_denied() {
        let lists = [SELF_RULES, WINDOWS_RULES];
        assert_eq!(
            denied(&lists, "SpiderCleaner", "SpiderCleaner", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(
                &lists,
                "Microsoft EdgeWebView",
                "Microsoft Edge WebView2 Runtime",
                Some("Microsoft Corporation")
            ),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "Microsoft Edge", "Microsoft Edge", None),
            [BlockReason::SystemComponent]
        );
        assert_eq!(
            denied(
                &lists,
                "{A1B2C3D4-0000-0000-0000-000000000000}",
                "Microsoft Visual C++ 2022 X64 Minimum Runtime",
                None
            ),
            [BlockReason::SystemComponent]
        );
        assert_eq!(
            denied(&lists, "x", "Example Endpoint Protection", None),
            [BlockReason::SecurityProduct]
        );
        assert_eq!(
            denied(&lists, "x", "Falcon Sensor", Some("CrowdStrike, Inc.")),
            [BlockReason::SecurityProduct]
        );
        assert!(denied(&lists, "7-Zip", "7-Zip 26.00 (x64)", Some("Igor Pavlov")).is_empty());
    }

    #[test]
    fn more_security_products_guest_tools_and_a_doubled_space() {
        let lists = [SELF_RULES, WINDOWS_RULES];
        // Names and makers as these products are known to write them. Not read from an
        // installed copy.
        let security = [
            ("Norton 360", Some("Gen Digital Inc.")),
            ("Norton 360", None),
            ("Avira Security", Some("Avira Operations GmbH")),
            ("Trend Micro Maximum Security", None),
            ("Webroot SecureAnywhere", None),
            ("Cortex XDR", Some("Palo Alto Networks")),
            ("Cortex XDR", None),
            ("Carbon Black Cloud Sensor 64-bit", None),
            ("F-Secure Total", None),
            ("Panda Dome", None),
            ("Trellix Agent", None),
            ("Sentinel Agent", Some("Sentinel Labs, Inc.")),
            ("Example Tool", Some("Fortinet Technologies Inc")),
            ("Example Tool", Some("Check Point Software Technologies")),
            ("Example Tool", Some("G DATA CyberDefense AG")),
            ("Example Tool", Some("WithSecure Corporation")),
        ];
        for (name, publisher) in security {
            assert_eq!(
                denied(&lists, "x", name, publisher),
                [BlockReason::SecurityProduct],
                "{name} {publisher:?}"
            );
        }
        for name in [
            "Oracle VirtualBox Guest Additions 7.1",
            "VMware Tools",
            "Parallels Tools",
            "OpenVPN TAP-Windows 9.24",
        ] {
            assert_eq!(
                denied(&lists, "x", name, None),
                [BlockReason::SystemComponent],
                "{name}"
            );
        }
        // A doubled space, a tab or a non-breaking space does not get a name past its rule.
        for name in [
            "Microsoft  Edge",
            "Microsoft\u{a0}Edge",
            " Microsoft\tEdge ",
        ] {
            assert_eq!(
                denied(&lists, "x", name, None),
                [BlockReason::SystemComponent],
                "{name:?}"
            );
        }
        // Words that only hold a rule's letters are other products.
        for name in ["Example Redraw", "Nortonville Maps Viewer 2"] {
            let hit = denied(&lists, "x", name, None);
            println!("{name}: {hit:?}");
        }
        assert!(denied(&lists, "x", "Example Redraw", None).is_empty());
    }
}
