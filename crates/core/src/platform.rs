//! Where an application runs, how it was installed and for whom.

use serde::{Deserialize, Serialize};

/// The operating systems SpiderCleaner is planned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Macos,
    Linux,
    Windows,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Macos, Platform::Linux, Platform::Windows];

    /// The platform this code was built for, if it is one of the three.
    pub const fn current() -> Option<Platform> {
        if cfg!(target_os = "macos") {
            Some(Platform::Macos)
        } else if cfg!(target_os = "linux") {
            Some(Platform::Linux)
        } else if cfg!(target_os = "windows") {
            Some(Platform::Windows)
        } else {
            None
        }
    }
}

/// How an application got onto the machine. The source decides which uninstall method is the
/// system's own. Each source belongs to exactly one platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallSource {
    /// macOS: an application bundle (`.app`) in an Applications folder.
    AppBundle,
    /// macOS: installed by an installer package (`.pkg`) that left a receipt.
    PkgReceipt,
    /// macOS: installed by Homebrew.
    Homebrew,
    /// Linux: a Debian package (dpkg, apt).
    Deb,
    /// Linux: a Flatpak application.
    Flatpak,
    /// Linux: a snap.
    Snap,
    /// Windows: a Windows Installer (MSI) product.
    Msi,
    /// Windows: an entry in the registry's uninstall list that is not an MSI product.
    UninstallEntry,
    /// Windows: an MSIX or AppX package.
    Msix,
}

impl InstallSource {
    pub const ALL: [InstallSource; 9] = [
        InstallSource::AppBundle,
        InstallSource::PkgReceipt,
        InstallSource::Homebrew,
        InstallSource::Deb,
        InstallSource::Flatpak,
        InstallSource::Snap,
        InstallSource::Msi,
        InstallSource::UninstallEntry,
        InstallSource::Msix,
    ];

    /// The one platform this source exists on.
    pub const fn platform(self) -> Platform {
        match self {
            InstallSource::AppBundle | InstallSource::PkgReceipt | InstallSource::Homebrew => {
                Platform::Macos
            }
            InstallSource::Deb | InstallSource::Flatpak | InstallSource::Snap => Platform::Linux,
            InstallSource::Msi | InstallSource::UninstallEntry | InstallSource::Msix => {
                Platform::Windows
            }
        }
    }
}

/// For whom an application is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    /// Only the signed-in user.
    CurrentUser,
    /// Every user of the machine. Changing it needs administrator rights.
    Machine,
}

impl Scope {
    pub const fn needs_admin(self) -> bool {
        matches!(self, Scope::Machine)
    }
}

/// For whom an application is installed, where the system's own records say something else
/// than the place of its entry does ([`Scope`]).
///
/// Only Windows needs it: Windows Installer writes the entry of a product for one user into
/// the list of the machine, so such an entry has `Scope::Machine`. This value is for the
/// wording and for the question whether the application is offered at all. No rule about
/// rights reads it: those go by the place of the entry, which is `Scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstalledFor {
    /// The system's own records say: for the user this program runs as, and not for all.
    ThisUser,
    /// The system's own records have it neither for all users nor for this one. It belongs to
    /// another user of the computer, or its record is left over.
    NotThisUser,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_has_install_sources() {
        for platform in Platform::ALL {
            let count = InstallSource::ALL
                .iter()
                .filter(|s| s.platform() == platform)
                .count();
            assert_eq!(count, 3, "{platform:?}");
        }
    }

    #[test]
    fn the_list_of_sources_has_no_duplicate() {
        let unique: std::collections::HashSet<_> = InstallSource::ALL.iter().collect();
        assert_eq!(unique.len(), InstallSource::ALL.len());
    }

    #[test]
    fn the_build_platform_is_known() {
        // The crate is only built for the three planned systems.
        let current = Platform::current().expect("built for macOS, Linux or Windows");
        assert!(Platform::ALL.contains(&current));
    }

    #[test]
    fn names_in_json_are_stable() {
        let json = |v: &dyn Fn() -> serde_json::Result<String>| v().unwrap();
        assert_eq!(
            json(&|| serde_json::to_string(&Platform::Macos)),
            "\"macos\""
        );
        assert_eq!(
            json(&|| serde_json::to_string(&InstallSource::PkgReceipt)),
            "\"pkg-receipt\""
        );
        assert_eq!(
            json(&|| serde_json::to_string(&InstallSource::UninstallEntry)),
            "\"uninstall-entry\""
        );
        assert_eq!(
            json(&|| serde_json::to_string(&Scope::CurrentUser)),
            "\"current-user\""
        );
        assert_eq!(
            serde_json::from_str::<Scope>("\"machine\"").unwrap(),
            Scope::Machine
        );
        assert!(serde_json::from_str::<Platform>("\"beos\"").is_err());
    }

    #[test]
    fn only_the_machine_scope_needs_admin_rights() {
        assert!(Scope::Machine.needs_admin());
        assert!(!Scope::CurrentUser.needs_admin());
    }
}
