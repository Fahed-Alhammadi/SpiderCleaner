//! The sample system: about a dozen made-up applications for the interface and screenshots.
//!
//! **Every name, publisher and identifier here is invented.** None is meant to be a real
//! product. Identifiers in reverse-domain form lie under `com.example`, a domain reserved for
//! examples, so none can be the identifier of a real application. The set shows each state the interface must be able to draw: applications that
//! uninstall cleanly, each way an uninstall can go wrong, applications that may not be
//! touched, two applications of one publisher that share a folder, and an identifier that is
//! the beginning of another one.

use super::{AppSpec, Behaviour, FixtureBuilder};
use crate::deny::{SELF_RULES, denied};
use spidercleaner_core::{BlockReason, InstallSource, PlaceId, Platform, Scope};

/// How one sample application looks on one system.
struct On {
    source: InstallSource,
    scope: Scope,
    id: &'static str,
}

const fn on(source: InstallSource, scope: Scope, id: &'static str) -> On {
    On { source, scope, id }
}

struct Sample {
    name: &'static str,
    publisher: &'static str,
    version: &'static str,
    /// macOS, Linux, Windows.
    on: [On; 3],
    behaviour: Behaviour,
    blockers: &'static [BlockReason],
    delay_ms: u64,
    cancellable: bool,
    leftovers: bool,
}

const USER: Scope = Scope::CurrentUser;
const MACHINE: Scope = Scope::Machine;
use InstallSource::{AppBundle, Deb, Flatpak, Homebrew, Msi, PkgReceipt, Snap, UninstallEntry};

const fn plain(
    name: &'static str,
    publisher: &'static str,
    version: &'static str,
    on: [On; 3],
) -> Sample {
    Sample {
        name,
        publisher,
        version,
        on,
        behaviour: Behaviour::Succeeds,
        blockers: &[],
        delay_ms: 0,
        cancellable: true,
        leftovers: true,
    }
}

static SAMPLES: [Sample; 13] = [
    plain(
        "Lumavane Notes",
        "Lumavane Labs",
        "4.2.1",
        [
            on(AppBundle, USER, "com.example.lumavane.notes"),
            on(Flatpak, USER, "com.example.lumavane.Notes"),
            on(UninstallEntry, USER, "LumavaneNotes"),
        ],
    ),
    // Its identifier starts with the one above. While it is installed, the folders named after
    // "com.example.lumavane.notes" are not proof of anything.
    plain(
        "Lumavane Notes Helper",
        "Lumavane Labs",
        "4.2.1",
        [
            on(AppBundle, USER, "com.example.lumavane.notes.helper"),
            on(Flatpak, USER, "com.example.lumavane.Notes.Helper"),
            on(UninstallEntry, USER, "LumavaneNotesHelper"),
        ],
    ),
    Sample {
        delay_ms: 600,
        ..plain(
            "Tidewick Mail",
            "Tidewick Software",
            "12.0",
            [
                on(AppBundle, USER, "com.example.tidewick.mail"),
                on(Flatpak, USER, "com.example.tidewick.Mail"),
                on(Msi, USER, "{7B1F4C2E-52A9-4D7C-9E61-0C3A5D8F2B14}"),
            ],
        )
    },
    Sample {
        behaviour: Behaviour::Fails { exit_code: 1 },
        ..plain(
            "Quillmoor Writer",
            "Quillmoor",
            "2.8.0",
            [
                on(AppBundle, USER, "com.example.quillmoor.writer"),
                on(Deb, MACHINE, "quillmoor-writer"),
                on(UninstallEntry, USER, "QuillmoorWriter"),
            ],
        )
    },
    Sample {
        behaviour: Behaviour::SaysDoneButStays,
        ..plain(
            "Havenreef Sync",
            "Havenreef Works",
            "7.14.3",
            [
                on(AppBundle, USER, "com.example.havenreef.sync"),
                on(Flatpak, USER, "com.example.havenreef.Sync"),
                on(UninstallEntry, USER, "HavenreefSync"),
            ],
        )
    },
    Sample {
        behaviour: Behaviour::NeedsRestart,
        ..plain(
            "Pixelgrove Paint",
            "Pixelgrove Studio",
            "2026.3",
            [
                on(AppBundle, USER, "com.example.pixelgrove.paint"),
                on(Snap, MACHINE, "pixelgrove-paint"),
                on(Msi, USER, "{2E9D6A50-8C14-4F3B-A7D2-91B6E0C4F583}"),
            ],
        )
    },
    Sample {
        behaviour: Behaviour::Cancelled,
        ..plain(
            "Cindervale Player",
            "Cindervale Project",
            "3.1.4",
            [
                on(AppBundle, USER, "com.example.cindervale.player"),
                on(Flatpak, USER, "com.example.cindervale.Player"),
                on(UninstallEntry, USER, "CindervalePlayer"),
            ],
        )
    },
    plain(
        "Brightmere Calendar",
        "Brightmere",
        "1.9.2",
        [
            on(AppBundle, USER, "com.example.brightmere.calendar"),
            on(Flatpak, USER, "com.example.brightmere.Calendar"),
            // An entry with its own uninstaller, so that every system has one application
            // that uninstalls cleanly and leaves something that can be chosen.
            on(UninstallEntry, USER, "BrightmereCalendar"),
        ],
    ),
    Sample {
        delay_ms: 600,
        cancellable: false,
        ..plain(
            "Fennick Terminal",
            "Fennick",
            "0.38.0",
            [
                on(Homebrew, USER, "fennick-terminal"),
                on(Deb, MACHINE, "fennick-terminal"),
                on(UninstallEntry, USER, "FennickTerminal"),
            ],
        )
    },
    Sample {
        blockers: &[BlockReason::Running],
        ..plain(
            "Saffrowell Chat",
            "Saffrowell Apps",
            "5.0.2",
            [
                on(AppBundle, USER, "com.example.saffrowell.chat"),
                on(Flatpak, USER, "com.example.saffrowell.Chat"),
                on(UninstallEntry, USER, "SaffrowellChat"),
            ],
        )
    },
    Sample {
        blockers: &[BlockReason::SecurityProduct, BlockReason::NeedsAdmin],
        leftovers: false,
        ..plain(
            "Ironbriar Shield",
            "Ironbriar Security",
            "11.4",
            [
                on(PkgReceipt, MACHINE, "com.example.ironbriar.shield"),
                on(Deb, MACHINE, "ironbriar-shield"),
                on(Msi, MACHINE, "{C40A7F19-3B6E-4E85-B2D7-6F1E9A0D5C32}"),
            ],
        )
    },
    Sample {
        blockers: &[BlockReason::NeedsAdmin],
        leftovers: false,
        ..plain(
            "Maplewick Print Driver",
            "Maplewick Systems",
            "6.2",
            [
                on(PkgReceipt, MACHINE, "com.example.maplewick.printdriver"),
                on(Deb, MACHINE, "maplewick-printdriver"),
                on(Msi, MACHINE, "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}"),
            ],
        )
    },
    // SpiderCleaner never offers to uninstall itself.
    Sample {
        blockers: &[BlockReason::SelfOrRuntime],
        leftovers: false,
        ..plain(
            "SpiderCleaner",
            "Fahed Alhammadi",
            env!("CARGO_PKG_VERSION"),
            [
                on(AppBundle, USER, "io.spidercleaner.desktop"),
                on(Deb, MACHINE, "spidercleaner"),
                on(UninstallEntry, USER, "io.spidercleaner.desktop"),
            ],
        )
    },
];

fn column(platform: Platform) -> usize {
    match platform {
        Platform::Macos => 0,
        Platform::Linux => 1,
        Platform::Windows => 2,
    }
}

/// The identifier of the one sample application that has no icon on `platform`: the last of
/// the list that is not SpiderCleaner itself. The app draws its own icon for that one.
pub(super) fn without_icon(platform: Platform) -> &'static str {
    let column = column(platform);
    SAMPLES
        .iter()
        .rev()
        .map(|sample| (sample.on[column].id, sample.name))
        .find(|(id, name)| denied(&[SELF_RULES], id, name, None).is_empty())
        .map(|(id, _)| id)
        .expect("a sample application that is not SpiderCleaner")
}

pub(super) fn sample(platform: Platform) -> FixtureBuilder {
    let column = column(platform);
    let mut builder = FixtureBuilder::new(platform);
    for sample in &SAMPLES {
        let on = &sample.on[column];
        let mut app = AppSpec::new(on.source, on.id, sample.name)
            .scope(on.scope)
            .version(sample.version)
            .publisher(sample.publisher)
            .behaviour(sample.behaviour)
            .slow(sample.delay_ms);
        if !sample.cancellable {
            app = app.not_cancellable();
        }
        for blocker in sample.blockers {
            app = app.blocked(*blocker);
        }
        if sample.leftovers {
            app = app.standard_leftovers();
        }
        builder = builder.app(app);
    }
    match platform {
        Platform::Macos => builder
            // Entries with names that are only similar. They are shown and can never be chosen.
            .app(
                AppSpec::new(
                    AppBundle,
                    "com.example.brightmere.tasks",
                    "Brightmere Tasks",
                )
                .version("1.2.0")
                .publisher("Brightmere")
                .leftover(PlaceId::MacCaches)
                .leftover(PlaceId::MacPreferences)
                .leftover_named(PlaceId::MacLogs, "com.example.brightmere.Tasks")
                .leftover_named(
                    PlaceId::MacApplicationSupport,
                    "com.example.brightmere.tasks-backup",
                ),
            )
            .shared_folder(
                "Library/Application Support/Lumavane Labs",
                &[("licence.json", 900), ("Shared/fonts.cache", 20_000)],
            )
            .shared_folder(
                "Library/Group Containers/group.com.example.lumavane",
                &[(
                    "Library/Preferences/group.com.example.lumavane.plist",
                    1_500,
                )],
            ),
        Platform::Linux => builder
            .shared_folder(".config/lumavane", &[("shared.conf", 700)])
            .shared_folder(".cache/lumavane", &[("thumbnails.db", 30_000)]),
        Platform::Windows => builder.shared_folder(
            "AppData/Roaming/Lumavane Labs",
            &[("licence.json", 900), ("Shared/fonts.cache", 20_000)],
        ),
    }
}
