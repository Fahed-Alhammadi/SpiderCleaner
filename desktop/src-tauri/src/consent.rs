//! The native confirmation before anything is changed.
//!
//! The text of a dialog is made here from what Rust holds: the sealed plan, the names from
//! Rust's own lists, the paths as Rust shows them. The window sends a plan ID and nothing else.
//! It cannot send a text, a path or an answer.
//!
//! [`Consent`] is the one way to an answer. The app puts [`NativeConsent`] there. A consent
//! that answers by itself exists only in the tests.

use crate::views::{Names, Originals, Owners, Paths, size_of, size_text};
use spidercleaner_core::{
    Category, Fingerprint, InstallSource, InstalledFor, ObjectKind, Plan, PlanAction, PlanKind,
    PurgeContent, Scope,
};
use spidercleaner_platform::{Elevation, UninstallMethod, UninstallPreview};
use std::path::Path;

/// One question with two buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub title: String,
    pub body: String,
    pub confirm: String,
    pub cancel: String,
    /// True for what cannot be undone: the dialog is shown as a warning.
    pub warning: bool,
}

/// Asks the person. True only when the person pressed the confirming button.
pub trait Consent: Send + Sync {
    fn ask(&self, prompt: &Prompt) -> bool;
    /// Shows a message with one button and does not wait for it. Not a question.
    fn tell(&self, message: &str);
}

/// What Rust knows besides the plan.
#[derive(Debug, Clone)]
pub struct PromptContext {
    pub names: Names,
    pub originals: Originals,
    /// The application and the category of each item of the recovery folder.
    pub owners: Owners,
    pub paths: Paths,
    /// True when the plan works on the made-up system of a development build.
    pub sample: bool,
    /// For an uninstall on a real system: what the adapter worked out that it will do. Rust's
    /// own copy, kept when the plan was made. The window cannot send one.
    pub preview: Option<UninstallPreview>,
}

/// How many paths a dialog names one by one.
///
/// A plan that deletes for good never has more actions than this, so its dialog names every
/// one of them (`AppCore::plan_purge`, `plan_purge_changed` and `run_plan` refuse a longer
/// one). A plan that can be undone may be longer: its dialog names the first ones and counts
/// the rest by application and category, from Rust's own data.
pub const MAX_LISTED: usize = 12;
const CANCEL: &str = "Cancel";

fn sample_line(ctx: &PromptContext) -> Option<String> {
    ctx.sample.then(|| {
        format!(
            "Sample data. ~ is the test folder {}. Nothing else on this computer is changed.",
            ctx.paths.home_shown()
        )
    })
}

/// The first 8 digits of the digest. The window shows the same while it waits.
pub fn short_digest(plan: &Plan) -> String {
    plan.digest().as_str().chars().take(8).collect()
}

/// How an application got onto the computer, in the words of the window: both are tested
/// against `desktop/contract/words.json`, so the dialog and the detail panel say the same.
fn source_text(source: InstallSource) -> &'static str {
    match source {
        InstallSource::AppBundle => "Application bundle",
        InstallSource::PkgReceipt => "Installer package",
        InstallSource::Homebrew => "Homebrew",
        InstallSource::Deb => "Debian package",
        InstallSource::Flatpak => "Flatpak",
        InstallSource::Snap => "Snap",
        InstallSource::Msi => "Windows Installer",
        InstallSource::UninstallEntry => "Installed program",
        InstallSource::Msix => "App package",
    }
}

fn scope_text(scope: Scope) -> &'static str {
    match scope {
        Scope::CurrentUser => "This user",
        Scope::Machine => "All users",
    }
}

/// For whom an application is installed, where the system's own records say something else
/// than the place of its entry. The window uses the same words (`contract/words.json`).
fn installed_for_text(installed_for: InstalledFor) -> &'static str {
    match installed_for {
        InstalledFor::ThisUser => "This user",
        InstalledFor::NotThisUser => "Not this user",
    }
}

fn category_text(category: Category) -> &'static str {
    match category {
        Category::Cache => "Caches",
        Category::Logs => "Logs",
        Category::Settings => "Settings",
        Category::Data => "Data",
    }
}

fn kind_text(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::File => "file",
        ObjectKind::Directory => "folder",
        ObjectKind::Symlink => "link",
        ObjectKind::Other => "other object",
    }
}

fn object_text(fingerprint: &Fingerprint) -> String {
    let (bytes, entries) = size_of(fingerprint);
    let entries = if entries == 1 {
        String::from("1 entry")
    } else {
        format!("{entries} entries")
    };
    format!(
        "{}, {}, {entries}",
        kind_text(fingerprint.kind),
        size_text(bytes)
    )
}

/// At most [`MAX_LISTED`] lines. What is left out is counted by its group (the second text
/// of each pair), so the dialog accounts for every action of the plan.
fn listed(lines: Vec<(String, String)>) -> Vec<String> {
    let more = lines.len().saturating_sub(MAX_LISTED);
    let mut out = Vec::new();
    let mut rest: Vec<(String, usize)> = Vec::new();
    for (index, (line, group)) in lines.into_iter().enumerate() {
        if index < MAX_LISTED {
            out.push(line);
        } else if let Some(entry) = rest.iter_mut().find(|(g, _)| *g == group) {
            entry.1 += 1;
        } else {
            rest.push((group, 1));
        }
    }
    if more > 0 {
        out.push(format!("and {more} more:"));
        out.extend(rest.into_iter().map(|(group, n)| format!("  {group}: {n}")));
    }
    out
}

fn join(blocks: Vec<Option<String>>) -> String {
    blocks
        .into_iter()
        .flatten()
        .filter(|block| !block.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// What an uninstall on a real system will do, as sentences: how, what the system named, and
/// whether the system will ask for a password. Written from the adapter's preview only.
fn preview_text(preview: &UninstallPreview) -> String {
    let named = || {
        let lines = preview
            .removes
            .iter()
            .map(|name| (name.clone(), String::from("Others")));
        listed(lines.collect()).join("\n")
    };
    let how = match preview.method {
        UninstallMethod::MacTrash => String::from(
            "SpiderCleaner moves the application to the Trash. You can put it back from there \
             until you empty the Trash.",
        ),
        UninstallMethod::AptRemove => {
            format!(
                "SpiderCleaner asks the package system to remove this package:\n{}",
                named()
            )
        }
        UninstallMethod::FlatpakUser => format!(
            "SpiderCleaner asks Flatpak to remove this application for your user:\n{}",
            named()
        ),
        UninstallMethod::WindowsUninstaller => String::from(
            "The uninstaller of the application opens. Follow its windows. SpiderCleaner \
             waits for it.",
        ),
        UninstallMethod::WindowsMsi => String::from(
            "Windows Installer removes the application. Follow its windows. SpiderCleaner \
             waits for it.",
        ),
    };
    // On Windows the entry of the application names the program. The person sees it before
    // it runs, and only this exact command is started afterwards.
    let command = preview
        .command
        .as_deref()
        .map(|command| format!("This is started:\n{}", shown_line(command)));
    let settings = (preview.method == UninstallMethod::AptRemove
        && preview.options.remove_system_settings)
        .then(|| {
            String::from(
                "Settings of the package for the whole system are removed too. Settings in \
                 your home folder are not touched.",
            )
        });
    let elevation = match preview.elevation {
        Elevation::None => None,
        Elevation::SystemPrompt => Some(String::from(
            "The system asks for your password once. SpiderCleaner never sees it.",
        )),
        Elevation::UninstallerMayAsk => Some(String::from(
            "The uninstaller may ask for administrator rights by itself.",
        )),
    };
    let after = match preview.method {
        UninstallMethod::MacTrash => {
            "Then SpiderCleaner checks that the application is gone. Leftovers are not touched \
             in this step."
        }
        _ => {
            "An uninstall cannot be undone from here. Then SpiderCleaner checks that the \
             application is gone. Leftovers are not touched in this step."
        }
    };
    join(vec![
        Some(how),
        command,
        settings,
        elevation,
        Some(String::from(after)),
    ])
}

/// One line of text from the system, for a dialog: no line break, no control character, and
/// not endless.
fn shown_line(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(600)
        .collect();
    cleaned.trim().to_owned()
}

/// The dialog of `run_plan`. Pure: the same plan and context give the same text.
pub fn prompt_for_plan(plan: &Plan, ctx: &PromptContext) -> Prompt {
    let body = plan.body();
    let plan_line = Some(format!("Plan {}", short_digest(plan)));
    let count = body.actions.len();
    let item_path = |action: &PlanAction| -> String {
        match action {
            PlanAction::NativeUninstall { app, .. } => app.id.to_string(),
            PlanAction::Quarantine { path, .. } => ctx.paths.shown(path),
            PlanAction::Restore { to, .. } => ctx.paths.shown(to),
            PlanAction::Purge { item, .. } => match ctx.originals.get(item) {
                Some(original) => ctx.paths.shown(original),
                None => format!("item {item}"),
            },
        }
    };
    let total: u64 = body
        .actions
        .iter()
        .map(|action| match action {
            PlanAction::NativeUninstall { .. } => 0,
            PlanAction::Quarantine { expect, .. }
            | PlanAction::Restore { expect, .. }
            | PlanAction::Purge { expect, .. } => size_of(expect).0,
        })
        .fold(0, u64::saturating_add);
    // The group an action is counted in when the dialog does not name it.
    let group = |action: &PlanAction| -> String {
        match action {
            PlanAction::NativeUninstall { .. } => String::from("Applications"),
            PlanAction::Quarantine { category, .. } => category_text(*category).to_owned(),
            PlanAction::Restore { item, .. } | PlanAction::Purge { item, .. } => {
                match ctx.owners.get(item) {
                    Some((app, category)) => format!(
                        "{}, {}",
                        ctx.names.name(app).unwrap_or_else(|| app.id.to_string()),
                        category_text(*category)
                    ),
                    None => String::from("Other items"),
                }
            }
        }
    };
    let paths = || {
        let lines = body.actions.iter().map(|a| (item_path(a), group(a)));
        Some(listed(lines.collect()).join("\n"))
    };
    // Every action, however many: for what cannot be undone.
    let all_paths = || {
        Some(
            body.actions
                .iter()
                .map(item_path)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };
    let app_name = || {
        body.app.as_ref().map_or_else(
            || String::from("the application"),
            |key| ctx.names.name(key).unwrap_or_else(|| key.id.to_string()),
        )
    };

    match body.kind {
        PlanKind::Uninstall => {
            let name = app_name();
            let facts = match body.actions.first() {
                Some(PlanAction::NativeUninstall { app, version }) => {
                    // The adapter's preview of this very application may know better than the
                    // place of the entry for whom it is installed (an MSI product on Windows).
                    let installed_for = ctx
                        .preview
                        .as_ref()
                        .filter(|preview| &preview.app == app)
                        .and_then(|preview| preview.installed_for)
                        .map_or_else(|| scope_text(app.scope), installed_for_text);
                    format!(
                        "Name: {name}\nVersion: {}\nIdentifier: {}\nSource: {}\nInstalled for: {installed_for}",
                        version.as_deref().unwrap_or("unknown"),
                        app.id,
                        source_text(app.source),
                    )
                }
                _ => String::new(),
            };
            Prompt {
                title: format!("Uninstall {name}?"),
                body: join(vec![
                    sample_line(ctx),
                    Some(facts),
                    Some(match &ctx.preview {
                        // Only the preview of this very application is ever shown.
                        Some(preview) if Some(&preview.app) == body.app.as_ref() => {
                            preview_text(preview)
                        }
                        _ => String::from(
                            "SpiderCleaner starts the system's own uninstaller. An uninstall \
                             cannot be undone from here. Then it checks that the application \
                             is gone. Leftovers are not touched in this step.",
                        ),
                    }),
                    plan_line,
                ]),
                confirm: String::from("Uninstall"),
                cancel: CANCEL.into(),
                warning: true,
            }
        }
        PlanKind::Cleanup => {
            let name = app_name();
            let mut per_category: Vec<(Category, u64, u64)> = Vec::new();
            let mut app_data = false;
            for action in &body.actions {
                if let PlanAction::Quarantine {
                    category,
                    class,
                    expect,
                    ..
                } = action
                {
                    app_data |= class.needs_data_loss_consent()
                        || matches!(category, Category::Settings | Category::Data);
                    let bytes = size_of(expect).0;
                    match per_category.iter_mut().find(|(c, _, _)| c == category) {
                        Some(entry) => {
                            entry.1 += 1;
                            entry.2 = entry.2.saturating_add(bytes);
                        }
                        None => per_category.push((*category, 1, bytes)),
                    }
                }
            }
            let categories = Category::ALL
                .iter()
                .filter_map(|category| per_category.iter().find(|(c, _, _)| c == category))
                .map(|(category, n, bytes)| {
                    format!("{}: {n}, {}", category_text(*category), size_text(*bytes))
                })
                .collect::<Vec<_>>()
                .join("\n");
            Prompt {
                title: if count == 1 {
                    format!("Move 1 leftover of {name} to the recovery folder?")
                } else {
                    format!("Move {count} leftovers of {name} to the recovery folder?")
                },
                body: join(vec![
                    sample_line(ctx),
                    Some(categories),
                    paths(),
                    app_data.then(|| {
                        String::from("This includes settings or data of the application.")
                    }),
                    Some(String::from(
                        "Nothing is deleted. You can put each one back from Recovery.",
                    )),
                    plan_line,
                ]),
                confirm: String::from("Move to recovery folder"),
                cancel: CANCEL.into(),
                warning: false,
            }
        }
        PlanKind::Restore => Prompt {
            title: if count == 1 {
                String::from("Put 1 item back?")
            } else {
                format!("Put {count} items back?")
            },
            body: join(vec![
                sample_line(ctx),
                paths(),
                Some(String::from(
                    "Each one goes back to where it was. Nothing is replaced: an item whose \
                     place is taken stays in the recovery folder.",
                )),
                plan_line,
            ]),
            confirm: String::from("Restore"),
            cancel: CANCEL.into(),
            warning: false,
        },
        PlanKind::Purge => {
            let changed = body.actions.iter().any(|action| {
                matches!(
                    action,
                    PlanAction::Purge {
                        content: PurgeContent::Changed { .. },
                        ..
                    }
                )
            });
            if !changed {
                return Prompt {
                    title: if count == 1 {
                        String::from("Delete 1 item for good?")
                    } else {
                        format!("Delete {count} items for good?")
                    },
                    body: join(vec![
                        sample_line(ctx),
                        all_paths(),
                        Some(format!("Total size: {}", size_text(total))),
                        Some(String::from("This cannot be undone.")),
                        plan_line,
                    ]),
                    confirm: String::from("Delete for good"),
                    cancel: CANCEL.into(),
                    warning: true,
                };
            }
            let items: Vec<String> = body
                .actions
                .iter()
                .map(|action| {
                    let mut lines = vec![item_path(action)];
                    if let PlanAction::Purge {
                        expect, content, ..
                    } = action
                    {
                        lines.push(format!("  Moved in: {}", object_text(expect)));
                        lines.push(match content {
                            PurgeContent::AsRecorded => String::from("  It is as it was moved in."),
                            PurgeContent::Changed { found: Some(now) } => {
                                format!("  There now: {}", object_text(now))
                            }
                            PurgeContent::Changed { found: None } => {
                                String::from("  Nothing is there now.")
                            }
                        });
                    }
                    lines.join("\n")
                })
                .collect();
            Prompt {
                title: if count == 1 {
                    String::from("Delete 1 changed item for good?")
                } else {
                    format!("Delete {count} changed items for good?")
                },
                body: join(vec![
                    sample_line(ctx),
                    Some(items.join("\n")),
                    Some(String::from(
                        "The content is not what SpiderCleaner moved in. It is deleted as it is \
                         now. This cannot be undone.",
                    )),
                    plan_line,
                ]),
                confirm: String::from("Delete changed content"),
                cancel: CANCEL.into(),
                warning: true,
            }
        }
    }
}

/// The dialog of `rebuild_journal`. `line` is where the journal is damaged.
pub fn prompt_for_rebuild(line: u64, sample_home: Option<&str>) -> Prompt {
    Prompt {
        title: String::from("Start a new recovery journal?"),
        body: join(vec![
            sample_home.map(|home| {
                format!(
                    "Sample data. ~ is the test folder {home}. Nothing else on this computer \
                     is changed."
                )
            }),
            Some(format!(
                "The journal of the recovery folder is damaged at line {line}. SpiderCleaner \
                 keeps the damaged file under a new name and starts a new journal. Items that \
                 are whole are taken into it. What only the old journal knew is lost: which \
                 items needed attention, and the record of what was restored or deleted."
            )),
        ]),
        confirm: String::from("Start a new journal"),
        cancel: CANCEL.into(),
        warning: true,
    }
}

/// The dialog of `reset_sample_data`. `sandbox` is the test folder that is replaced.
pub fn prompt_for_reset(sandbox: &Path) -> Prompt {
    Prompt {
        title: String::from("Reset the sample data?"),
        body: format!(
            "The made-up applications, the recovery folder and the history of this development \
             build are replaced by a fresh set. Folder: {}. Nothing else on this computer is \
             changed.",
            sandbox.display()
        ),
        confirm: String::from("Reset sample data"),
        cancel: CANCEL.into(),
        warning: true,
    }
}

/// The message when the window or the app is asked to close while a job runs. Not a question.
pub const JOB_STILL_RUNNING: &str = "A job is still running. Wait for it or cancel it first.";

/// The native dialog, opened from Rust on the thread that asks. Never call it on the main
/// thread: it blocks until the person answers.
///
/// The app opens the system's dialog itself, without a plugin in between. A layer that turns
/// "the dialog ended without a button" into the label of a button would make that ending a
/// yes or a no depending on the order of the buttons. Here the one thing that counts as a yes
/// is the report that the confirming button itself was pressed ([`Ending::Pressed`] with its
/// label). Everything else is a no: the other button, Escape, the close button, a dialog the
/// system took away, a dialog that could not be opened.
pub struct NativeConsent<R: tauri::Runtime> {
    app: tauri::AppHandle<R>,
}

impl<R: tauri::Runtime> NativeConsent<R> {
    pub fn new(app: tauri::AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: tauri::Runtime> Consent for NativeConsent<R> {
    fn ask(&self, prompt: &Prompt) -> bool {
        is_yes(&native::ask(&self.app, prompt), &prompt.confirm)
    }

    fn tell(&self, message: &str) {
        native::tell(&self.app, message);
    }
}

/// How a dialog ended, as the system reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ending {
    /// A button was pressed. The text is the label of that button.
    Pressed(String),
    /// No button was pressed: Escape, the close button, a dialog that went away or never opened.
    NoButton,
}

/// Only the confirming button is a yes.
pub(crate) fn is_yes(ending: &Ending, confirm: &str) -> bool {
    matches!(ending, Ending::Pressed(label) if label == confirm)
}

/// The two buttons in the order the dialog gets them.
///
/// For a step that cannot be undone, Cancel comes first. On macOS the first button of an alert
/// is the one the Return key presses, and a button named "Cancel" takes the Escape key (seen
/// in a development run, 2026-12-24). On Windows the first button of a task dialog is its
/// default (Microsoft's documentation of `nDefaultButton`; not seen in a running app). So
/// Return and Escape both mean no, and only a click on the other button confirms. A step that
/// can be undone keeps its confirming button first.
///
/// The order decides only which key presses which button. It never decides what an ending
/// without a button means: that is always a no ([`is_yes`]). Linux does not use this order:
/// its dialog names its default button itself (`consent/gtk_dialog.rs`).
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn button_order(prompt: &Prompt) -> (String, String) {
    if prompt.warning {
        (prompt.cancel.clone(), prompt.confirm.clone())
    } else {
        (prompt.confirm.clone(), prompt.cancel.clone())
    }
}

/// macOS and Windows: the system's alert through `rfd`, asked directly.
#[cfg(any(target_os = "macos", windows))]
mod native {
    use super::{Ending, Prompt, button_order};
    use tauri::Manager;

    /// What `rfd` reports for a dialog with two buttons of its own. A pressed button arrives
    /// as its label. Every other ending arrives as something else and is "no button": `rfd`
    /// reports `Cancel` for every response of the system that is not one of the two buttons.
    pub(crate) fn ending(result: rfd::MessageDialogResult) -> Ending {
        match result {
            rfd::MessageDialogResult::Custom(label) => Ending::Pressed(label),
            rfd::MessageDialogResult::Ok
            | rfd::MessageDialogResult::Yes
            | rfd::MessageDialogResult::No
            | rfd::MessageDialogResult::Cancel => Ending::NoButton,
        }
    }

    pub(super) fn ask<R: tauri::Runtime>(app: &tauri::AppHandle<R>, prompt: &Prompt) -> Ending {
        let (first, second) = button_order(prompt);
        let prompt = prompt.clone();
        let window = app.get_webview_window(crate::MAIN_WINDOW);
        let (answer, answered) = std::sync::mpsc::channel();
        // The dialog is made and started on the main thread and waited for on a thread of its
        // own. This thread waits for the answer.
        let started = app.run_on_main_thread(move || {
            let mut dialog = rfd::AsyncMessageDialog::new()
                .set_title(prompt.title)
                .set_description(prompt.body)
                .set_level(if prompt.warning {
                    rfd::MessageLevel::Warning
                } else {
                    rfd::MessageLevel::Info
                })
                .set_buttons(rfd::MessageButtons::OkCancelCustom(first, second));
            if let Some(window) = &window {
                dialog = dialog.set_parent(window);
            }
            let shown = dialog.show();
            std::thread::spawn(move || {
                let _ = answer.send(tauri::async_runtime::block_on(shown));
            });
        });
        if started.is_err() {
            return Ending::NoButton;
        }
        // A dialog that never answers (its thread died) is no answer.
        answered.recv().map_or(Ending::NoButton, ending)
    }

    pub(super) fn tell<R: tauri::Runtime>(app: &tauri::AppHandle<R>, message: &str) {
        let window = app.get_webview_window(crate::MAIN_WINDOW);
        let message = message.to_owned();
        let _ = app.run_on_main_thread(move || {
            let mut dialog = rfd::AsyncMessageDialog::new()
                .set_title("SpiderCleaner")
                .set_description(message)
                .set_level(rfd::MessageLevel::Info)
                .set_buttons(rfd::MessageButtons::Ok);
            if let Some(window) = &window {
                dialog = dialog.set_parent(window);
            }
            let shown = dialog.show();
            std::thread::spawn(move || {
                let _ = tauri::async_runtime::block_on(shown);
            });
        });
    }

    #[cfg(test)]
    mod tests {
        use super::super::{Prompt, is_yes, prompt_for_rebuild, prompt_for_reset};
        use super::*;
        use rfd::MessageDialogResult as R;

        /// Every prompt, and every answer `rfd` can give for it, through the mapping the app
        /// uses. The only yes is the label of the confirming button.
        #[test]
        fn only_a_press_of_the_confirming_button_is_a_yes_whatever_the_order() {
            let reset = prompt_for_reset(std::path::Path::new("/s"));
            let rebuild = prompt_for_rebuild(1, None);
            let harmless = Prompt {
                warning: false,
                ..reset.clone()
            };
            for prompt in [reset, rebuild, harmless] {
                let (first, second) = button_order(&prompt);
                assert!(is_yes(
                    &ending(R::Custom(prompt.confirm.clone())),
                    &prompt.confirm
                ));
                for no in [
                    // What rfd reports when the dialog ended without one of the two buttons.
                    R::Cancel,
                    R::Ok,
                    R::Yes,
                    R::No,
                    R::Custom(prompt.cancel.clone()),
                    R::Custom(String::new()),
                ] {
                    assert!(
                        !is_yes(&ending(no.clone()), &prompt.confirm),
                        "{no:?} with the buttons {first:?}, {second:?}"
                    );
                }
            }
        }
    }
}

/// Linux: a GTK dialog of the app's own, with Cancel as the default of a warning.
#[cfg(target_os = "linux")]
mod native {
    use super::gtk_dialog::{self, Spec};
    use super::{Ending, Prompt};
    use gtk::prelude::*;
    use tauri::Manager;

    fn parent<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<gtk::Window> {
        app.get_webview_window(crate::MAIN_WINDOW)
            .and_then(|window| window.gtk_window().ok())
            .map(|window| window.upcast())
    }

    pub(super) fn ask<R: tauri::Runtime>(app: &tauri::AppHandle<R>, prompt: &Prompt) -> Ending {
        let (answer, answered) = std::sync::mpsc::channel();
        let handle = app.clone();
        let prompt = prompt.clone();
        let confirm = prompt.confirm.clone();
        // GTK is used on the main thread only. This thread waits for the answer.
        let started = app.run_on_main_thread(move || {
            let spec = Spec {
                title: &prompt.title,
                body: &prompt.body,
                confirm: &prompt.confirm,
                cancel: &prompt.cancel,
                warning: prompt.warning,
            };
            gtk_dialog::show(parent(&handle).as_ref(), &spec, move |yes| {
                let _ = answer.send(yes);
            });
        });
        if started.is_err() {
            return Ending::NoButton;
        }
        // A dialog that goes away without a response drops the sender: no answer is a no.
        match answered.recv() {
            Ok(true) => Ending::Pressed(confirm),
            Ok(false) | Err(_) => Ending::NoButton,
        }
    }

    pub(super) fn tell<R: tauri::Runtime>(app: &tauri::AppHandle<R>, message: &str) {
        let handle = app.clone();
        let message = message.to_owned();
        let _ = app.run_on_main_thread(move || {
            gtk_dialog::tell(parent(&handle).as_ref(), "SpiderCleaner", &message);
        });
    }
}

/// Any other system has no dialog, so nothing can be confirmed there.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod native {
    use super::{Ending, Prompt};

    pub(super) fn ask<R: tauri::Runtime>(_: &tauri::AppHandle<R>, _: &Prompt) -> Ending {
        Ending::NoButton
    }

    pub(super) fn tell<R: tauri::Runtime>(_: &tauri::AppHandle<R>, _: &str) {}
}

#[cfg(target_os = "linux")]
mod gtk_dialog;

// Used by the tests that run the fixture.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    type Answer = Box<dyn Fn(&Prompt) -> bool + Send + Sync>;

    /// Answers by itself and keeps what it was asked. Tests only.
    pub struct FakeConsent {
        answer: Mutex<Answer>,
        pub asked: Mutex<Vec<Prompt>>,
        pub told: Mutex<Vec<String>>,
    }

    impl FakeConsent {
        pub fn says(answer: bool) -> std::sync::Arc<Self> {
            Self::with(move |_| answer)
        }

        pub fn with(
            answer: impl Fn(&Prompt) -> bool + Send + Sync + 'static,
        ) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                answer: Mutex::new(Box::new(answer)),
                asked: Mutex::new(Vec::new()),
                told: Mutex::new(Vec::new()),
            })
        }

        pub fn set(&self, answer: impl Fn(&Prompt) -> bool + Send + Sync + 'static) {
            *self.answer.lock().unwrap() = Box::new(answer);
        }

        pub fn count(&self) -> usize {
            self.asked.lock().unwrap().len()
        }

        pub fn last(&self) -> Prompt {
            self.asked.lock().unwrap().last().cloned().unwrap()
        }
    }

    impl Consent for FakeConsent {
        fn ask(&self, prompt: &Prompt) -> bool {
            self.asked.lock().unwrap().push(prompt.clone());
            let answer = self.answer.lock().unwrap();
            answer(prompt)
        }

        fn tell(&self, message: &str) {
            self.told.lock().unwrap().push(message.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{
        AppId, AppKey, Classification, FileIdentity, ItemId, PLAN_FORMAT, PLAN_TTL_MS, PlanBody,
        PlanId, Platform, RelPath, TreeSummary,
    };
    use std::path::PathBuf;

    const T: u64 = 1_798_100_000_000;

    fn notes() -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new("com.example.lumavane.notes").unwrap(),
        }
    }

    fn ctx(sample: bool) -> PromptContext {
        let mut names = Names::default();
        names.add(&notes(), "Lumavane Notes", Some("4.2.1"));
        PromptContext {
            names,
            originals: Originals::new(),
            owners: Owners::new(),
            paths: Paths {
                base: PathBuf::from("/data/sandbox"),
                home: RelPath::parse("home").unwrap(),
                backslash: false,
            },
            sample,
            preview: None,
        }
    }

    fn file(ino: u64, size: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino },
            kind: ObjectKind::File,
            size,
            mtime_ns: 5,
            tree: None,
        }
    }

    fn folder(ino: u64, bytes: u64, entries: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino },
            kind: ObjectKind::Directory,
            size: 0,
            mtime_ns: 0,
            tree: Some(TreeSummary {
                digest: "d".repeat(64),
                entries,
                bytes,
            }),
        }
    }

    fn seal(kind: PlanKind, app: Option<AppKey>, actions: Vec<PlanAction>) -> Plan {
        Plan::seal(PlanBody {
            format: PLAN_FORMAT,
            id: PlanId::from_u128(0x22),
            kind,
            created_at_ms: T,
            expires_at_ms: T + PLAN_TTL_MS,
            platform: Platform::Macos,
            root: FileIdentity { dev: 1, ino: 2 },
            app,
            inventory_generation: None,
            actions,
        })
        .unwrap()
    }

    fn quarantine(n: u128, path: &str, category: Category, expect: Fingerprint) -> PlanAction {
        PlanAction::Quarantine {
            item: ItemId::from_u128(n),
            path: RelPath::parse(path).unwrap(),
            category,
            class: match category {
                Category::Cache | Category::Logs => Classification::VerifiedTransient,
                Category::Settings | Category::Data => Classification::VerifiedAppData,
            },
            expect,
        }
    }

    /// The dialog names the source and for whom it is installed in the words of the window
    /// (`t.source` and `t.scope` in `desktop/src/text.ts` come from the same file).
    #[test]
    fn the_dialog_names_a_source_and_a_scope_in_the_words_of_the_window() {
        let words: serde_json::Value =
            serde_json::from_str(include_str!("../../contract/words.json")).unwrap();
        for source in InstallSource::ALL {
            let key = serde_json::to_value(source).unwrap();
            assert_eq!(
                words["source"][key.as_str().unwrap()].as_str(),
                Some(source_text(source)),
                "{source:?}"
            );
        }
        assert_eq!(
            words["source"].as_object().unwrap().len(),
            InstallSource::ALL.len()
        );
        for scope in [Scope::CurrentUser, Scope::Machine] {
            let key = serde_json::to_value(scope).unwrap();
            assert_eq!(
                words["scope"][key.as_str().unwrap()].as_str(),
                Some(scope_text(scope)),
                "{scope:?}"
            );
        }
        assert_eq!(words["scope"].as_object().unwrap().len(), 2);
        for installed_for in [InstalledFor::ThisUser, InstalledFor::NotThisUser] {
            let key = serde_json::to_value(installed_for).unwrap();
            assert_eq!(
                words["installedFor"][key.as_str().unwrap()].as_str(),
                Some(installed_for_text(installed_for)),
                "{installed_for:?}"
            );
        }
        assert_eq!(words["installedFor"].as_object().unwrap().len(), 2);
        // One wording for "this user", whichever record says it.
        assert_eq!(
            installed_for_text(InstalledFor::ThisUser),
            scope_text(Scope::CurrentUser)
        );
    }

    #[test]
    fn an_uninstall_is_asked_with_what_rust_knows_of_the_application() {
        let plan = seal(
            PlanKind::Uninstall,
            Some(notes()),
            vec![PlanAction::NativeUninstall {
                app: notes(),
                version: Some("4.2.1".into()),
            }],
        );
        let prompt = prompt_for_plan(&plan, &ctx(true));
        assert_eq!(prompt.title, "Uninstall Lumavane Notes?");
        assert_eq!(prompt.confirm, "Uninstall");
        assert_eq!(prompt.cancel, "Cancel");
        assert!(prompt.warning);
        let digits = short_digest(&plan);
        assert_eq!(digits.len(), 8);
        // The test folder is written with the separators of the system.
        let home = ctx(true).paths.home_shown();
        #[cfg(unix)]
        assert_eq!(home, "/data/sandbox/home");
        assert_eq!(
            prompt.body,
            format!(
                "Sample data. ~ is the test folder {home}. Nothing else on this \
                 computer is changed.\n\n\
                 Name: Lumavane Notes\nVersion: 4.2.1\nIdentifier: com.example.lumavane.notes\n\
                 Source: Application bundle\nInstalled for: This user\n\n\
                 SpiderCleaner starts the system's own uninstaller. An uninstall cannot be \
                 undone from here. Then it checks that the application is gone. Leftovers are \
                 not touched in this step.\n\n\
                 Plan {digits}"
            )
        );
        // Outside sample mode the first line is not there.
        let real = prompt_for_plan(&plan, &ctx(false));
        assert!(real.body.starts_with("Name: Lumavane Notes"));
        assert!(!real.body.contains("Sample data"));
    }

    /// The dialog of an uninstall on a real system says what the adapter worked out: the way,
    /// the exact names, the password prompt and the option. All of it from Rust's own copy.
    #[test]
    fn an_uninstall_on_a_real_system_says_what_the_adapter_worked_out() {
        use spidercleaner_platform::{Elevation, UninstallMethod, UninstallOptions};
        let plan = seal(
            PlanKind::Uninstall,
            Some(notes()),
            vec![PlanAction::NativeUninstall {
                app: notes(),
                version: Some("4.2.1".into()),
            }],
        );
        let preview = |method, removes: &[&str], elevation, purge| UninstallPreview {
            app: notes(),
            method,
            options: UninstallOptions {
                remove_system_settings: purge,
            },
            removes: removes.iter().map(|name| (*name).to_owned()).collect(),
            elevation,
            installed_for: None,
            command: None,
        };
        let body = |preview: UninstallPreview| {
            let mut ctx = ctx(false);
            ctx.preview = Some(preview);
            prompt_for_plan(&plan, &ctx).body
        };

        let trash = body(preview(
            UninstallMethod::MacTrash,
            &["Lumavane Notes.app"],
            Elevation::None,
            false,
        ));
        assert!(trash.contains("moves the application to the Trash"));
        assert!(trash.contains("put it back from there"));
        assert!(!trash.contains("cannot be undone"));
        assert!(!trash.contains("password"));

        let apt = body(preview(
            UninstallMethod::AptRemove,
            &["lumavane-notes"],
            Elevation::SystemPrompt,
            false,
        ));
        assert!(
            apt.contains("asks the package system to remove this package:\nlumavane-notes\n\n")
        );
        assert!(!apt.contains("This is started"));
        assert!(apt.contains("The system asks for your password once."));
        assert!(apt.contains("cannot be undone from here"));
        assert!(!apt.contains("Settings of the package"));
        let purge = body(preview(
            UninstallMethod::AptRemove,
            &["lumavane-notes"],
            Elevation::SystemPrompt,
            true,
        ));
        assert!(purge.contains(
            "Settings of the package for the whole system are removed too. Settings in your \
             home folder are not touched."
        ));

        let flatpak = body(preview(
            UninstallMethod::FlatpakUser,
            &["com.example.lumavane.notes/x86_64/stable"],
            Elevation::None,
            // Flatpak has nothing to purge: the sentence about settings is for apt only.
            true,
        ));
        assert!(flatpak.contains("for your user:\ncom.example.lumavane.notes/x86_64/stable"));
        assert!(!flatpak.contains("Settings of the package"));

        let windows = body(preview(
            UninstallMethod::WindowsUninstaller,
            &["Lumavane Notes"],
            Elevation::UninstallerMayAsk,
            false,
        ));
        assert!(windows.contains("The uninstaller of the application opens. Follow its windows."));
        assert!(windows.contains("may ask for administrator rights by itself"));
        let msi = body(preview(
            UninstallMethod::WindowsMsi,
            &["Lumavane Notes"],
            Elevation::None,
            false,
        ));
        assert!(msi.contains("Windows Installer removes the application."));
        assert!(!msi.contains("administrator rights"));
        // The plan of these tests names an application of the current user.
        assert!(msi.contains("\nInstalled for: This user\n"));
        // On Windows the dialog names the program and its arguments, on one line.
        let mut named = preview(
            UninstallMethod::WindowsUninstaller,
            &["Lumavane Notes"],
            Elevation::None,
            false,
        );
        named.command =
            Some("\"C:\\Program Files\\Lumavane Notes\\unins000.exe\" /LOG\nsecond line".into());
        let named = body(named);
        assert!(named.contains(
            "This is started:\n\"C:\\Program Files\\Lumavane Notes\\unins000.exe\" /LOG second line\n\n"
        ));

        // No text promises more than was checked, and none is for sample data.
        for text in [&trash, &apt, &purge, &flatpak, &windows, &msi] {
            assert!(text.starts_with("Name: Lumavane Notes"));
            assert!(text.contains("checks that the application is gone"));
            for word in ["100%", "complete", "every trace", "Sample data"] {
                assert!(!text.contains(word), "{word}: {text}");
            }
        }

        // A preview of another application is never shown: the plain text stands instead.
        let mut other = preview(
            UninstallMethod::MacTrash,
            &["Other.app"],
            Elevation::None,
            false,
        );
        other.app.id = spidercleaner_core::AppId::new("com.example.other").unwrap();
        let plain = body(other);
        assert!(plain.contains("starts the system's own uninstaller"));
        assert!(!plain.contains("Other.app"));
    }

    /// Windows Installer writes the entry of a product for one user into the machine's list.
    /// The dialog names for whom the product is installed as the adapter's preview of this
    /// very application says it, and gives no hint about rights the uninstall will not need.
    #[test]
    fn an_msi_product_of_this_user_is_named_so_in_the_dialog() {
        use spidercleaner_platform::{Elevation, UninstallMethod, UninstallOptions};
        let product = AppKey {
            source: InstallSource::Msi,
            scope: Scope::Machine,
            id: AppId::new("{A1B2C3D4-1111-2222-3333-444455556666}").unwrap(),
        };
        let plan = Plan::seal(PlanBody {
            format: PLAN_FORMAT,
            id: PlanId::from_u128(0x22),
            kind: PlanKind::Uninstall,
            created_at_ms: T,
            expires_at_ms: T + PLAN_TTL_MS,
            platform: Platform::Windows,
            root: FileIdentity { dev: 1, ino: 2 },
            app: Some(product.clone()),
            inventory_generation: None,
            actions: vec![PlanAction::NativeUninstall {
                app: product.clone(),
                version: Some("1.0.0".into()),
            }],
        })
        .unwrap();
        let preview = |app: &AppKey, installed_for, elevation| UninstallPreview {
            app: app.clone(),
            method: UninstallMethod::WindowsMsi,
            options: UninstallOptions::default(),
            removes: vec!["Example Suite".to_owned()],
            elevation,
            installed_for,
            command: Some("msiexec.exe /x {A1B2C3D4-1111-2222-3333-444455556666}".into()),
        };
        let body = |preview: Option<UninstallPreview>| {
            let mut ctx = ctx(false);
            ctx.preview = preview;
            prompt_for_plan(&plan, &ctx).body
        };

        let own = body(Some(preview(
            &product,
            Some(InstalledFor::ThisUser),
            Elevation::None,
        )));
        assert!(own.contains("Source: Windows Installer\nInstalled for: This user\n"));
        assert!(!own.contains("All users"));
        assert!(!own.contains("administrator rights"));
        assert!(
            own.contains(
                "This is started:\nmsiexec.exe /x {A1B2C3D4-1111-2222-3333-444455556666}\n"
            )
        );

        // A product for all users, and one Windows Installer said nothing about: as before.
        let machine = body(Some(preview(&product, None, Elevation::UninstallerMayAsk)));
        assert!(machine.contains("Source: Windows Installer\nInstalled for: All users\n"));
        assert!(machine.contains("may ask for administrator rights by itself"));

        // What a preview of another application says is never borrowed, and without a
        // preview the place of the entry is all that is known.
        let mut other = product.clone();
        other.id = AppId::new("{99999999-1111-2222-3333-444455556666}").unwrap();
        for foreign in [
            Some(preview(
                &other,
                Some(InstalledFor::ThisUser),
                Elevation::None,
            )),
            None,
        ] {
            let text = body(foreign);
            assert!(text.contains("Installed for: All users\n"), "{text}");
            assert!(!text.contains("This user"), "{text}");
        }
    }

    #[test]
    fn an_application_without_a_name_is_asked_by_its_identifier() {
        let plan = seal(
            PlanKind::Uninstall,
            Some(notes()),
            vec![PlanAction::NativeUninstall {
                app: notes(),
                version: None,
            }],
        );
        let mut ctx = ctx(false);
        ctx.names = Names::default();
        let prompt = prompt_for_plan(&plan, &ctx);
        assert_eq!(prompt.title, "Uninstall com.example.lumavane.notes?");
        assert!(prompt.body.contains("Version: unknown"));
    }

    #[test]
    fn a_cleanup_lists_categories_paths_and_says_when_settings_are_in_it() {
        let cache = quarantine(
            0x31,
            "home/Library/Caches/com.example.lumavane.notes",
            Category::Cache,
            folder(10, 48_000, 12),
        );
        let prefs = quarantine(
            0x32,
            "home/Library/Preferences/com.example.lumavane.notes.plist",
            Category::Settings,
            file(11, 1_500),
        );
        let plan = seal(PlanKind::Cleanup, Some(notes()), vec![cache.clone(), prefs]);
        let prompt = prompt_for_plan(&plan, &ctx(false));
        assert_eq!(
            prompt.title,
            "Move 2 leftovers of Lumavane Notes to the recovery folder?"
        );
        assert_eq!(prompt.confirm, "Move to recovery folder");
        assert!(!prompt.warning);
        assert_eq!(
            prompt.body,
            format!(
                "Caches: 1, 48 kB\nSettings: 1, 1.5 kB\n\n\
                 ~/Library/Caches/com.example.lumavane.notes\n\
                 ~/Library/Preferences/com.example.lumavane.notes.plist\n\n\
                 This includes settings or data of the application.\n\n\
                 Nothing is deleted. You can put each one back from Recovery.\n\n\
                 Plan {}",
                short_digest(&plan)
            )
        );

        let only_cache = seal(PlanKind::Cleanup, Some(notes()), vec![cache]);
        let prompt = prompt_for_plan(&only_cache, &ctx(false));
        assert_eq!(
            prompt.title,
            "Move 1 leftover of Lumavane Notes to the recovery folder?"
        );
        assert!(!prompt.body.contains("settings or data"));
    }

    #[test]
    fn more_than_twelve_paths_end_with_how_many_are_left_out() {
        let actions: Vec<PlanAction> = (0..15u64)
            .map(|n| {
                quarantine(
                    u128::from(n) + 1,
                    &format!("home/Library/Caches/c{n:02}"),
                    Category::Cache,
                    file(100 + n, 10),
                )
            })
            .collect();
        let plan = seal(PlanKind::Cleanup, Some(notes()), actions);
        let prompt = prompt_for_plan(&plan, &ctx(false));
        assert!(prompt.title.starts_with("Move 15 leftovers"));
        assert!(
            prompt
                .body
                .contains("~/Library/Caches/c11\nand 3 more:\n  Caches: 3\n\n")
        );
        assert!(!prompt.body.contains("c12"));
        assert!(prompt.body.contains("Caches: 15, 150 bytes"));
    }

    #[test]
    fn a_long_restore_counts_what_it_does_not_name_by_application_and_category() {
        let mut ctx = ctx(false);
        let actions: Vec<PlanAction> = (0..15u64)
            .map(|n| {
                let item = ItemId::from_u128(u128::from(n) + 1);
                // The last three: two caches of Notes and one item Rust has no record of.
                if n < 14 {
                    let category = if n == 12 {
                        Category::Settings
                    } else {
                        Category::Cache
                    };
                    ctx.owners.insert(item, (notes(), category));
                }
                PlanAction::Restore {
                    item,
                    to: RelPath::parse(&format!("home/Library/Caches/r{n:02}")).unwrap(),
                    expect: file(100 + n, 10),
                }
            })
            .collect();
        let plan = seal(PlanKind::Restore, None, actions);
        let prompt = prompt_for_plan(&plan, &ctx);
        assert_eq!(prompt.title, "Put 15 items back?");
        assert!(prompt.body.contains(
            "~/Library/Caches/r11\nand 3 more:\n  Lumavane Notes, Settings: 1\n  \
             Lumavane Notes, Caches: 1\n  Other items: 1\n\n"
        ));
        // The count of the title, the named lines and the counted rest agree.
        assert_eq!(
            prompt.body.matches("~/Library/Caches/r").count(),
            MAX_LISTED
        );
    }

    #[test]
    fn a_dialog_for_what_cannot_be_undone_names_every_action() {
        // More than the app layer lets through. The dialog itself still hides nothing.
        let mut ctx = ctx(false);
        let actions: Vec<PlanAction> = (0..15u64)
            .map(|n| {
                let item = ItemId::from_u128(u128::from(n) + 1);
                ctx.originals.insert(
                    item,
                    RelPath::parse(&format!("home/Library/Caches/com.example.app{n:02}")).unwrap(),
                );
                purge(
                    u128::from(n) + 1,
                    file(100 + n, 10),
                    PurgeContent::AsRecorded,
                )
            })
            .collect();
        let plan = seal(PlanKind::Purge, None, actions);
        let prompt = prompt_for_plan(&plan, &ctx);
        assert_eq!(prompt.title, "Delete 15 items for good?");
        for n in 0..15 {
            assert!(
                prompt.body.contains(&format!("com.example.app{n:02}\n")),
                "{n}"
            );
        }
        assert!(!prompt.body.contains("more"));

        let changed: Vec<PlanAction> = (0..15u64)
            .map(|n| {
                purge(
                    u128::from(n) + 1,
                    file(100 + n, 10),
                    PurgeContent::Changed { found: None },
                )
            })
            .collect();
        let prompt = prompt_for_plan(&seal(PlanKind::Purge, None, changed), &ctx);
        assert_eq!(prompt.body.matches("Nothing is there now.").count(), 15);
        assert!(!prompt.body.contains("more"));
    }

    #[test]
    fn a_restore_says_that_nothing_is_replaced() {
        let plan = seal(
            PlanKind::Restore,
            None,
            vec![PlanAction::Restore {
                item: ItemId::from_u128(0x31),
                to: RelPath::parse("home/Library/Caches/com.example.lumavane.notes").unwrap(),
                expect: folder(10, 48_000, 12),
            }],
        );
        let prompt = prompt_for_plan(&plan, &ctx(false));
        assert_eq!(prompt.title, "Put 1 item back?");
        assert_eq!(prompt.confirm, "Restore");
        assert!(!prompt.warning);
        assert_eq!(
            prompt.body,
            format!(
                "~/Library/Caches/com.example.lumavane.notes\n\n\
                 Each one goes back to where it was. Nothing is replaced: an item whose place \
                 is taken stays in the recovery folder.\n\n\
                 Plan {}",
                short_digest(&plan)
            )
        );
    }

    fn purge(n: u128, expect: Fingerprint, content: PurgeContent) -> PlanAction {
        PlanAction::Purge {
            item: ItemId::from_u128(n),
            expect,
            content,
        }
    }

    fn purge_ctx() -> PromptContext {
        let mut ctx = ctx(false);
        ctx.originals.insert(
            ItemId::from_u128(0x31),
            RelPath::parse("home/Library/Caches/com.example.lumavane.notes").unwrap(),
        );
        ctx.originals.insert(
            ItemId::from_u128(0x32),
            RelPath::parse("home/Library/Preferences/com.example.lumavane.notes.plist").unwrap(),
        );
        ctx
    }

    #[test]
    fn a_purge_names_the_paths_the_size_and_that_it_cannot_be_undone() {
        let plan = seal(
            PlanKind::Purge,
            None,
            vec![
                purge(0x31, folder(10, 48_000, 12), PurgeContent::AsRecorded),
                purge(0x32, file(11, 1_500), PurgeContent::AsRecorded),
            ],
        );
        let prompt = prompt_for_plan(&plan, &purge_ctx());
        assert_eq!(prompt.title, "Delete 2 items for good?");
        assert_eq!(prompt.confirm, "Delete for good");
        assert!(prompt.warning);
        assert_eq!(
            prompt.body,
            format!(
                "~/Library/Caches/com.example.lumavane.notes\n\
                 ~/Library/Preferences/com.example.lumavane.notes.plist\n\n\
                 Total size: 49.5 kB\n\n\
                 This cannot be undone.\n\n\
                 Plan {}",
                short_digest(&plan)
            )
        );
        // An item Rust cannot place is named by its ID, never left out.
        let prompt = prompt_for_plan(&plan, &ctx(false));
        assert!(
            prompt
                .body
                .contains("item 00000000000000000000000000000031")
        );
    }

    #[test]
    fn a_purge_of_changed_content_shows_both_sides() {
        let plan = seal(
            PlanKind::Purge,
            None,
            vec![
                purge(
                    0x31,
                    folder(10, 48_000, 12),
                    PurgeContent::Changed {
                        found: Some(folder(10, 48_512, 13)),
                    },
                ),
                purge(0x32, file(11, 1_500), PurgeContent::Changed { found: None }),
            ],
        );
        let prompt = prompt_for_plan(&plan, &purge_ctx());
        assert_eq!(prompt.title, "Delete 2 changed items for good?");
        assert_eq!(prompt.confirm, "Delete changed content");
        assert!(prompt.warning);
        assert_eq!(
            prompt.body,
            format!(
                "~/Library/Caches/com.example.lumavane.notes\n  \
                 Moved in: folder, 48 kB, 12 entries\n  \
                 There now: folder, 48.5 kB, 13 entries\n\
                 ~/Library/Preferences/com.example.lumavane.notes.plist\n  \
                 Moved in: file, 1.5 kB, 1 entry\n  \
                 Nothing is there now.\n\n\
                 The content is not what SpiderCleaner moved in. It is deleted as it is now. \
                 This cannot be undone.\n\n\
                 Plan {}",
                short_digest(&plan)
            )
        );
    }

    #[test]
    fn the_rebuild_and_reset_dialogs_say_what_is_lost() {
        let rebuild = prompt_for_rebuild(12, None);
        assert_eq!(rebuild.title, "Start a new recovery journal?");
        assert_eq!(rebuild.confirm, "Start a new journal");
        assert!(rebuild.body.starts_with(
            "The journal of the recovery folder is damaged at line 12. SpiderCleaner keeps"
        ));
        assert!(rebuild.body.contains("is lost"));
        assert!(
            prompt_for_rebuild(3, Some("/x/home"))
                .body
                .starts_with("Sample data. ~ is the test folder /x/home.")
        );

        let reset = prompt_for_reset(Path::new("/data/sandbox"));
        assert_eq!(reset.title, "Reset the sample data?");
        assert_eq!(reset.confirm, "Reset sample data");
        assert_eq!(
            reset.body,
            "The made-up applications, the recovery folder and the history of this development \
             build are replaced by a fresh set. Folder: /data/sandbox. Nothing else on this \
             computer is changed."
        );
    }

    #[test]
    fn only_the_confirming_button_is_a_yes() {
        let pressed = |label: &str| Ending::Pressed(label.to_owned());
        assert!(is_yes(&pressed("Delete for good"), "Delete for good"));
        for no in [
            pressed("Cancel"),
            pressed(""),
            pressed("delete for good"),
            pressed("Delete for good "),
            Ending::NoButton,
        ] {
            assert!(!is_yes(&no, "Delete for good"), "{no:?}");
        }
        // Every dialog has two different buttons, and the other one is always Cancel.
        let reset = prompt_for_reset(Path::new("/s"));
        let rebuild = prompt_for_rebuild(1, None);
        for prompt in [reset, rebuild] {
            assert_eq!(prompt.cancel, "Cancel");
            assert_ne!(prompt.confirm, prompt.cancel);
        }
    }

    #[test]
    fn a_dialog_that_ends_without_a_button_is_a_no_in_either_order() {
        // The order of the buttons decides which key presses which. It must never decide what
        // "no button" means. Both orders, both kinds of prompt.
        let reset = prompt_for_reset(Path::new("/s"));
        let harmless = Prompt {
            warning: false,
            ..reset.clone()
        };
        for prompt in [reset, harmless] {
            let (first, second) = button_order(&prompt);
            assert_ne!(first, second);
            assert!(!is_yes(&Ending::NoButton, &prompt.confirm));
            // Whichever button stands first, only the confirming label is a yes.
            for label in [&first, &second] {
                assert_eq!(
                    is_yes(&Ending::Pressed(label.clone()), &prompt.confirm),
                    *label == prompt.confirm
                );
            }
        }
    }

    #[test]
    fn return_never_confirms_what_cannot_be_undone() {
        let reset = prompt_for_reset(Path::new("/s"));
        assert!(reset.warning);
        // Cancel first: it is the button Return presses.
        assert_eq!(
            button_order(&reset),
            ("Cancel".to_owned(), "Reset sample data".to_owned())
        );
        // A step that can be undone keeps its confirming button first.
        let harmless = Prompt {
            warning: false,
            ..reset
        };
        assert_eq!(button_order(&harmless).0, "Reset sample data");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_default_of_a_warning_is_cancel_and_only_accept_is_a_yes() {
        use gtk::ResponseType;
        assert_eq!(gtk_dialog::default_response(true), ResponseType::Cancel);
        assert_eq!(gtk_dialog::default_response(false), ResponseType::Accept);
        assert!(gtk_dialog::is_yes(ResponseType::Accept));
        for no in [
            ResponseType::Cancel,
            ResponseType::DeleteEvent,
            ResponseType::Close,
            ResponseType::None,
            ResponseType::Ok,
            ResponseType::Yes,
            ResponseType::Apply,
            ResponseType::No,
            ResponseType::Reject,
            ResponseType::Other(7),
        ] {
            assert!(!gtk_dialog::is_yes(no), "{no:?}");
        }
    }

    #[test]
    fn no_dialog_text_has_a_dash_or_a_promise_of_completeness() {
        let plan = seal(
            PlanKind::Purge,
            None,
            vec![purge(0x31, file(1, 1), PurgeContent::AsRecorded)],
        );
        let texts = [
            prompt_for_plan(&plan, &purge_ctx()).body,
            prompt_for_rebuild(1, None).body,
            prompt_for_reset(Path::new("/s")).body,
            JOB_STILL_RUNNING.to_owned(),
        ];
        for text in texts {
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "{text}"
            );
            assert!(!text.contains("100%") && !text.to_lowercase().contains("complete"));
        }
    }
}
