//! Installed applications as an adapter reports them.

use crate::ids::AppId;
use crate::platform::{InstallSource, InstalledFor, Scope};
use serde::{Deserialize, Serialize};

/// What names one installed application: where it came from, for whom, and its native identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppKey {
    pub source: InstallSource,
    pub scope: Scope,
    pub id: AppId,
}

/// Why an application is not offered for uninstalling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockReason {
    /// SpiderCleaner itself, or something it runs on.
    SelfOrRuntime,
    SystemComponent,
    SecurityProduct,
    NeedsAdmin,
    UnsupportedSource,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRecord {
    pub key: AppKey,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub blockers: Vec<BlockReason>,
    /// Set only where the system's own records name another owner than `key.scope` does.
    /// `None`: the application is installed for whom `key.scope` says. See [`InstalledFor`].
    pub installed_for: Option<InstalledFor>,
    /// When the system's own records say the application was put on this computer, or last
    /// replaced by an update: no system tells the two apart for every application. `None`: not
    /// known. For showing and for the order of the list only. Nothing is ever decided by it.
    pub installed: Option<InstalledWhen>,
}

/// A day or an instant an adapter read for [`AppRecord::installed`].
///
/// Windows records a calendar day without a time or a zone (`Day`). macOS and dpkg give an
/// instant (`At`, milliseconds since 1970 in UTC). The window turns both into the local day.
/// The constructors answer `None` for a value outside 1980 to 2199: that is "not known", never
/// a date in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum InstalledWhen {
    Day { year: u16, month: u8, day: u8 },
    At { ms: u64 },
}

/// 1980-01-01T00:00:00Z in milliseconds.
const FIRST_MS: u64 = 315_532_800_000;
/// 2200-01-01T00:00:00Z in milliseconds.
const END_MS: u64 = 7_258_118_400_000;

impl InstalledWhen {
    /// A calendar day that exists, from 1980 to 2199.
    pub fn day(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        ((1980..2200).contains(&year) && (1..=days).contains(&day)).then_some(Self::Day {
            year,
            month,
            day,
        })
    }

    /// An instant from 1980 to 2199.
    pub fn at_ms(ms: u64) -> Option<Self> {
        (FIRST_MS..END_MS).contains(&ms).then_some(Self::At { ms })
    }

    /// Reads the eight digits `YYYYMMDD` and nothing else: no sign, no space, no other kind of
    /// digit.
    pub fn from_yyyymmdd(text: &str) -> Option<Self> {
        if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Self::day(
            text[0..4].parse().ok()?,
            text[4..6].parse().ok()?,
            text[6..8].parse().ok()?,
        )
    }
}

/// One reading of the list of installed applications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    /// Grows with every reading of one adapter.
    pub generation: u64,
    pub taken_at_ms: u64,
    /// False when a part of the system could not be read. An incomplete list proves nothing
    /// about what is not in it.
    pub complete: bool,
    pub apps: Vec<AppRecord>,
}

impl Inventory {
    pub fn find(&self, key: &AppKey) -> Option<&AppRecord> {
        self.apps.iter().find(|a| &a.key == key)
    }
}

/// The check right before an uninstall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub app: AppRecord,
    pub inventory_generation: u64,
    pub blockers: Vec<BlockReason>,
}

/// What the system's own uninstaller said. It is a claim: only a new inventory proves a removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum NativeOutcome {
    Succeeded,
    Failed {
        exit_code: Option<i32>,
        message: String,
    },
    Cancelled,
    NeedsRestart,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new(id).unwrap(),
        }
    }

    #[test]
    fn keys_differ_by_source_scope_and_id() {
        let a = key("com.example.notes");
        assert_eq!(a, key("com.example.notes"));
        assert_ne!(a, key("com.example.Notes"));
        assert_ne!(
            a,
            AppKey {
                scope: Scope::Machine,
                ..a.clone()
            }
        );
        assert_ne!(
            a,
            AppKey {
                source: InstallSource::Homebrew,
                ..a.clone()
            }
        );
        let mut keys = [key("b.b.b"), key("a.a.a")];
        keys.sort();
        assert_eq!(keys[0].id.as_str(), "a.a.a");
    }

    #[test]
    fn an_inventory_finds_by_the_whole_key() {
        let record = AppRecord {
            key: key("com.example.notes"),
            name: "Notes".into(),
            version: Some("1.0".into()),
            publisher: None,
            blockers: vec![],
            installed_for: None,
            installed: None,
        };
        let inv = Inventory {
            generation: 1,
            taken_at_ms: 0,
            complete: true,
            apps: vec![record],
        };
        assert!(inv.find(&key("com.example.notes")).is_some());
        assert!(inv.find(&key("com.example.other")).is_none());
        let machine = AppKey {
            scope: Scope::Machine,
            ..key("com.example.notes")
        };
        assert!(inv.find(&machine).is_none());
    }

    #[test]
    fn an_install_date_is_a_real_day_or_instant_or_nothing() {
        assert_eq!(
            InstalledWhen::from_yyyymmdd("20260312"),
            Some(InstalledWhen::Day {
                year: 2026,
                month: 3,
                day: 12
            })
        );
        assert!(InstalledWhen::from_yyyymmdd("20240229").is_some());
        assert!(InstalledWhen::from_yyyymmdd("20000229").is_some());
        for bad in [
            "",
            "2026312",
            "202603120",
            "20260230",
            "20250229",
            "21000229",
            "20261301",
            "20260001",
            "20260100",
            "19791231",
            "22000101",
            "2026-3-1",
            " 2026031",
            "+2026031",
            "202603\u{0661}",
            "12/03/26",
        ] {
            assert_eq!(InstalledWhen::from_yyyymmdd(bad), None, "{bad:?}");
        }
        assert_eq!(InstalledWhen::at_ms(0), None);
        assert_eq!(InstalledWhen::at_ms(FIRST_MS - 1), None);
        assert_eq!(
            InstalledWhen::at_ms(FIRST_MS),
            Some(InstalledWhen::At { ms: FIRST_MS })
        );
        assert!(InstalledWhen::at_ms(END_MS - 1).is_some());
        assert_eq!(InstalledWhen::at_ms(END_MS), None);
        assert_eq!(InstalledWhen::at_ms(u64::MAX), None);
        assert_eq!(
            serde_json::to_string(&InstalledWhen::day(2026, 3, 12)).unwrap(),
            r#"{"kind":"day","year":2026,"month":3,"day":12}"#
        );
        assert_eq!(
            serde_json::to_string(&InstalledWhen::at_ms(1_798_100_000_000)).unwrap(),
            r#"{"kind":"at","ms":1798100000000}"#
        );
    }

    #[test]
    fn names_in_json_are_stable() {
        assert_eq!(
            serde_json::to_string(&key("com.example.notes")).unwrap(),
            r#"{"source":"app-bundle","scope":"current-user","id":"com.example.notes"}"#
        );
        assert_eq!(
            serde_json::to_string(&BlockReason::SelfOrRuntime).unwrap(),
            "\"self-or-runtime\""
        );
        assert_eq!(
            serde_json::to_string(&NativeOutcome::Succeeded).unwrap(),
            r#"{"outcome":"succeeded"}"#
        );
        let failed = NativeOutcome::Failed {
            exit_code: Some(3),
            message: "no".into(),
        };
        let json = serde_json::to_string(&failed).unwrap();
        assert_eq!(json, r#"{"outcome":"failed","exitCode":3,"message":"no"}"#);
        assert_eq!(
            serde_json::from_str::<NativeOutcome>(&json).unwrap(),
            failed
        );
        // A key with a bad identifier is refused when read.
        assert!(
            serde_json::from_str::<AppKey>(
                r#"{"source":"app-bundle","scope":"current-user","id":""}"#
            )
            .is_err()
        );
    }
}
