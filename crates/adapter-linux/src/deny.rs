//! What is never offered for uninstalling on Linux, as data. The rules for SpiderCleaner itself
//! are `spidercleaner_platform::deny::SELF_RULES` and always come first.
//!
//! The list is a second barrier. The first is what dpkg itself says: a package that is
//! `Essential: yes`, `Protected: yes` or of priority `required`, `important` or `standard` is
//! read-only, and so is every package whose simulated removal would take anything along that is
//! not its own unused dependency. This list adds what those fields do not cover.

use spidercleaner_core::BlockReason;
use spidercleaner_platform::deny::{DenyMatch, DenyRule};

/// The fields of dpkg that make a package a part of the system, whatever its name.
pub const SYSTEM_PRIORITIES: &[&str] = &["required", "important", "standard"];

/// A part of the system with exactly this package name.
const fn system_part(package: &'static str) -> DenyRule {
    DenyRule::id(DenyMatch::Equals, package, BlockReason::SystemComponent)
}

/// A part of the system and every package whose name starts with the same words.
const fn system_part_family(start: &'static str) -> DenyRule {
    DenyRule::id(DenyMatch::StartsWith, start, BlockReason::SystemComponent)
}

pub const LINUX_RULES: &[DenyRule] = &[
    // The Debian package of SpiderCleaner, should the bundler write its name with a hyphen.
    // (`spidercleaner` and the application ID are in `SELF_RULES`.)
    DenyRule::id(
        DenyMatch::Equals,
        "spider-cleaner",
        BlockReason::SelfOrRuntime,
    ),
    // What SpiderCleaner runs on: the web view and the toolkit of a Tauri app.
    DenyRule::id(
        DenyMatch::StartsWith,
        "libwebkit2gtk-",
        BlockReason::SelfOrRuntime,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "libgtk-3-",
        BlockReason::SelfOrRuntime,
    ),
    // The package system and the things that start and show the desktop. Removing one of these
    // through a desktop entry would leave a system that cannot install or cannot log in.
    DenyRule::id(DenyMatch::Equals, "apt", BlockReason::SystemComponent),
    DenyRule::id(DenyMatch::Equals, "dpkg", BlockReason::SystemComponent),
    DenyRule::id(DenyMatch::Equals, "snapd", BlockReason::SystemComponent),
    DenyRule::id(DenyMatch::Equals, "flatpak", BlockReason::SystemComponent),
    DenyRule::id(DenyMatch::Equals, "systemd", BlockReason::SystemComponent),
    DenyRule::id(
        DenyMatch::StartsWith,
        "linux-image-",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "gnome-shell",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(DenyMatch::Equals, "gdm3", BlockReason::SystemComponent),
    DenyRule::id(
        DenyMatch::StartsWith,
        "ubuntu-desktop",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::Equals,
        "gnome-control-center",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "plasma-desktop",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "polkit",
        BlockReason::SystemComponent,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "policykit-1",
        BlockReason::SystemComponent,
    ),
    // The session of every other desktop that Debian 13, Ubuntu 24.04 and Ubuntu 26.04 carry: the
    // packages that log the person in, draw the windows and the panel, and the settings
    // program that comes with them. Several own a shown desktop file ("Log Out", "Panel",
    // "System Settings"), so they would be in the list. The names were looked up in the three
    // archives on 2026-12-25 (`apt-cache policy` in a container of each). A file manager, a
    // terminal and the like are applications and are not named here.
    //
    // GNOME, besides the lines above.
    system_part_family("gnome-session"),
    system_part_family("gnome-settings-daemon"),
    system_part("mutter"),
    system_part("gnome-core"),
    system_part("gnome"),
    system_part("ubuntu-session"),
    // KDE Plasma.
    system_part_family("plasma-workspace"),
    system_part("plasma-session-wayland"),
    system_part("kwin-x11"),
    system_part("kwin-wayland"),
    system_part("systemsettings"),
    system_part("kde-plasma-desktop"),
    system_part("kde-standard"),
    system_part("kde-full"),
    system_part_family("kubuntu-desktop"),
    // Xfce.
    system_part("xfce4"),
    system_part("xfce4-session"),
    system_part("xfce4-panel"),
    system_part("xfwm4"),
    system_part("xfdesktop4"),
    system_part("xfce4-settings"),
    system_part_family("xubuntu-desktop"),
    system_part("xubuntu-core"),
    // Cinnamon.
    system_part("cinnamon"),
    system_part("cinnamon-session"),
    system_part("cinnamon-settings-daemon"),
    system_part("cinnamon-control-center"),
    system_part("cinnamon-screensaver"),
    system_part("cinnamon-core"),
    system_part("cinnamon-desktop-environment"),
    system_part("muffin"),
    system_part_family("ubuntucinnamon-desktop"),
    // MATE.
    system_part("mate-session-manager"),
    system_part("mate-panel"),
    system_part("marco"),
    system_part("mate-settings-daemon"),
    system_part("mate-control-center"),
    system_part("mate-desktop"),
    system_part("mate-core"),
    system_part_family("mate-desktop-environment"),
    system_part_family("ubuntu-mate-desktop"),
    system_part("ubuntu-mate-core"),
    // LXQt and LXDE, and the window manager both use.
    system_part("lxqt"),
    system_part("lxqt-core"),
    system_part("lxqt-session"),
    system_part("lxqt-panel"),
    system_part("lxqt-config"),
    system_part_family("lubuntu-desktop"),
    system_part("lxde"),
    system_part("lxde-core"),
    system_part("lxsession"),
    system_part("lxpanel"),
    system_part("openbox"),
    // Budgie, Unity, UKUI and the other Ubuntu flavours.
    system_part_family("budgie-desktop"),
    system_part("budgie-core"),
    system_part_family("ubuntu-budgie-desktop"),
    system_part_family("ubuntu-unity-desktop"),
    system_part("unity-session"),
    system_part_family("ubuntustudio-desktop"),
    system_part_family("edubuntu-desktop"),
    system_part_family("ubuntukylin-desktop"),
    system_part("ukui-session-manager"),
    system_part("ukui-desktop-environment"),
    // Debian's desktop tasks.
    system_part("task-desktop"),
    system_part("task-gnome-desktop"),
    system_part("task-kde-desktop"),
    system_part("task-xfce-desktop"),
    system_part("task-cinnamon-desktop"),
    system_part("task-mate-desktop"),
    system_part("task-lxqt-desktop"),
    system_part("task-lxde-desktop"),
    // The login screens and the display servers.
    system_part("sddm"),
    system_part("lightdm"),
    system_part("lightdm-gtk-greeter"),
    system_part("slick-greeter"),
    system_part("lxdm"),
    system_part("xdm"),
    system_part("slim"),
    system_part("greetd"),
    system_part("xorg"),
    system_part("xserver-xorg"),
    system_part("xserver-xorg-core"),
    system_part("xwayland"),
    // Security products.
    DenyRule::id(DenyMatch::Equals, "apparmor", BlockReason::SecurityProduct),
    DenyRule::id(DenyMatch::Equals, "ufw", BlockReason::SecurityProduct),
    DenyRule::id(DenyMatch::Equals, "gufw", BlockReason::SecurityProduct),
    DenyRule::id(
        DenyMatch::StartsWith,
        "clamav",
        BlockReason::SecurityProduct,
    ),
    DenyRule::id(
        DenyMatch::StartsWith,
        "firewalld",
        BlockReason::SecurityProduct,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_platform::deny::{SELF_RULES, denied, well_formed};

    #[test]
    fn the_list_is_well_formed() {
        assert!(well_formed(LINUX_RULES));
        assert!(SYSTEM_PRIORITIES.iter().all(|p| *p == p.to_lowercase()));
    }

    #[test]
    fn spidercleaner_its_runtime_and_the_system_are_denied() {
        let lists = [SELF_RULES, LINUX_RULES];
        assert_eq!(
            denied(&lists, "spidercleaner", "SpiderCleaner", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "io.spidercleaner.desktop", "SpiderCleaner", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "spider-cleaner", "Spider Cleaner", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "libwebkit2gtk-4.1-0", "WebKitGTK", None),
            [BlockReason::SelfOrRuntime]
        );
        assert_eq!(
            denied(&lists, "gnome-shell", "GNOME Shell", None),
            [BlockReason::SystemComponent]
        );
        assert_eq!(
            denied(&lists, "ufw", "Firewall", None),
            [BlockReason::SecurityProduct]
        );
        assert!(denied(&lists, "gnome-calculator", "Calculator", None).is_empty());
        assert!(denied(&lists, "org.example.Notes", "Notes", None).is_empty());
    }

    /// Every name here was found in the archive of Debian 13, Ubuntu 24.04 or Ubuntu 26.04.
    #[test]
    fn the_session_of_every_common_desktop_is_denied() {
        let lists = [SELF_RULES, LINUX_RULES];
        for package in [
            // GNOME
            "gnome-shell",
            "gnome-session",
            "gnome-session-bin",
            "gnome-session-common",
            "gnome-settings-daemon",
            "mutter",
            "gnome-core",
            "gnome",
            "ubuntu-session",
            "ubuntu-desktop",
            "ubuntu-desktop-minimal",
            "gdm3",
            // KDE Plasma
            "plasma-workspace",
            "plasma-workspace-wayland",
            "plasma-session-wayland",
            "plasma-desktop",
            "kwin-x11",
            "kwin-wayland",
            "systemsettings",
            "kde-plasma-desktop",
            "kde-standard",
            "kde-full",
            "kubuntu-desktop",
            "sddm",
            // Xfce
            "xfce4",
            "xfce4-session",
            "xfce4-panel",
            "xfwm4",
            "xfdesktop4",
            "xfce4-settings",
            "xubuntu-desktop",
            "xubuntu-desktop-minimal",
            "xubuntu-core",
            "lightdm",
            "lightdm-gtk-greeter",
            "slick-greeter",
            // Cinnamon
            "cinnamon",
            "cinnamon-session",
            "cinnamon-settings-daemon",
            "cinnamon-control-center",
            "cinnamon-screensaver",
            "cinnamon-core",
            "cinnamon-desktop-environment",
            "muffin",
            "ubuntucinnamon-desktop",
            // MATE
            "mate-session-manager",
            "mate-panel",
            "marco",
            "mate-settings-daemon",
            "mate-control-center",
            "mate-desktop",
            "mate-core",
            "mate-desktop-environment",
            "mate-desktop-environment-core",
            "ubuntu-mate-desktop",
            "ubuntu-mate-core",
            // LXQt and LXDE
            "lxqt",
            "lxqt-core",
            "lxqt-session",
            "lxqt-panel",
            "lxqt-config",
            "lubuntu-desktop",
            "lxde",
            "lxde-core",
            "lxsession",
            "lxpanel",
            "lxdm",
            "openbox",
            // Budgie, Unity, UKUI, other flavours
            "budgie-desktop",
            "budgie-desktop-environment",
            "budgie-core",
            "ubuntu-budgie-desktop",
            "ubuntu-unity-desktop",
            "unity-session",
            "ubuntustudio-desktop",
            "edubuntu-desktop",
            "ubuntukylin-desktop",
            "ukui-session-manager",
            "ukui-desktop-environment",
            // Debian's tasks, login screens, display servers
            "task-desktop",
            "task-gnome-desktop",
            "task-kde-desktop",
            "task-xfce-desktop",
            "task-cinnamon-desktop",
            "task-mate-desktop",
            "task-lxqt-desktop",
            "task-lxde-desktop",
            "xdm",
            "slim",
            "greetd",
            "xorg",
            "xserver-xorg",
            "xserver-xorg-core",
            "xwayland",
        ] {
            assert_eq!(
                denied(&lists, package, "A Name", None),
                [BlockReason::SystemComponent],
                "{package}"
            );
        }
    }

    /// Applications that come with those desktops stay applications.
    #[test]
    fn the_applications_of_those_desktops_are_not_denied() {
        let lists = [SELF_RULES, LINUX_RULES];
        for package in [
            "thunar",
            "xfce4-terminal",
            "xfce4-panel-profiles",
            "xfce4-taskmanager",
            "nemo",
            "kate",
            "konsole",
            "dolphin",
            "mate-calc",
            "mate-terminal",
            "caja",
            "pcmanfm-qt",
            "lxqt-archiver",
            "lxterminal",
            "lightdm-gtk-greeter-settings",
            "gnome-terminal",
            "mutter-common-bin-x",
            "gnomekiss",
            "cinnamon-l10n-viewer-x",
            "task-spooler",
            "xorgxrdp",
            "slimjet",
        ] {
            assert!(
                denied(&lists, package, "A Name", None).is_empty(),
                "{package}"
            );
        }
    }
}
