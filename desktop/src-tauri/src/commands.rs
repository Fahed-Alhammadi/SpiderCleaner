//! The commands the window may call. Each one is also named in `build.rs` (which creates its
//! permission), in `dto::COMMANDS` and in `contract/commands.json`, and granted in
//! `capabilities/main.json`.
//!
//! A command is thin: arguments in, one call on the state, a view out. What it may take from
//! the window is an ID, an `AppKey`, a number, a settings change, one choice for an uninstall,
//! or the name of a link, a document or a permission page of the system's settings. No command takes a path, an address, a text to show or an answer to a
//! confirmation: a test reads this file and checks every argument type.
//!
//! The engine blocks, so every command that touches it runs on a blocking thread.

use crate::about;
use crate::core_state::AppCore;
use crate::dto::{
    AboutDocument, AboutInfo, AccessGapId, AppDataView, AppDetailView, AppSizeView, AppStateView,
    AppsView, ConfirmedStateView, DocumentId, ErrorCode, HistoryView, IpcError, LinkId, PlanView,
    RecoveryView, RemovalsView, RunOutcomeView, ScanView, Settings, SettingsChange,
    UninstallChoice, UpdateStateView,
};
use crate::settings::SettingsStore;
use crate::updater::Updater;
use spidercleaner_core::{AppKey, CandidateId, Clock, ItemId, JobId, PlanId, ScanId};
use std::sync::Arc;
use tauri::{AppHandle, Runtime, State};

/// Runs `work` on a blocking thread and waits for it.
async fn blocking<T, F>(work: F) -> Result<T, IpcError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, IpcError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| {
            Err(IpcError::new(
                ErrorCode::Internal,
                "the work stopped before it answered",
            ))
        })
}

// ---- state and lists ----

#[tauri::command]
pub async fn app_state(core: State<'_, Arc<AppCore>>) -> Result<AppStateView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || Ok(core.state())).await
}

#[tauri::command]
pub async fn refresh_state(core: State<'_, Arc<AppCore>>) -> Result<AppStateView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.refresh()).await
}

#[tauri::command]
pub async fn list_apps(core: State<'_, Arc<AppCore>>) -> Result<AppsView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.list_apps()).await
}

#[tauri::command]
pub async fn list_removals(core: State<'_, Arc<AppCore>>) -> Result<RemovalsView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.list_removals()).await
}

#[tauri::command]
pub async fn list_recovery(core: State<'_, Arc<AppCore>>) -> Result<RecoveryView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.list_recovery()).await
}

#[tauri::command]
pub async fn list_history(
    core: State<'_, Arc<AppCore>>,
    limit: u32,
) -> Result<HistoryView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.list_history(limit)).await
}

/// What the adapter says about one application: why it is listed read-only, how it would be
/// uninstalled, where it is. Reads only.
#[tauri::command]
pub async fn app_detail(
    core: State<'_, Arc<AppCore>>,
    app: AppKey,
) -> Result<AppDetailView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.app_detail(&app)).await
}

/// The icon of one application: the bytes of a PNG or an SVG file, not JSON. An empty answer
/// means "no icon", and so does every failure to read one. Reads only.
#[tauri::command]
pub async fn app_icon(
    core: State<'_, Arc<AppCore>>,
    app: AppKey,
) -> Result<tauri::ipc::Response, IpcError> {
    let core = Arc::clone(core.inner());
    let icon = blocking(move || Ok(core.icon(&app))).await?;
    Ok(tauri::ipc::Response::new(
        icon.map(|icon| icon.bytes().to_vec()).unwrap_or_default(),
    ))
}

/// How large one application is: `bytes` and whether that is all of it. `bytes: null` means
/// "not known", and so does every failure to read a size. Reads only.
#[tauri::command]
pub async fn app_size(core: State<'_, Arc<AppCore>>, app: AppKey) -> Result<AppSizeView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || Ok(core.size(&app))).await
}

/// "Data it keeps": the folders an installed application keeps under its exact identifier,
/// with their sizes. For showing only. Never an error: "busy" while a job runs, "gone" for
/// an application that is not listed. Reads only.
#[tauri::command]
pub async fn app_data(core: State<'_, Arc<AppCore>>, app: AppKey) -> Result<AppDataView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || Ok(core.data(&app))).await
}

// ---- plans ----

/// `options` is what the person chose besides the application. Leaving it out means "no" to
/// each choice.
#[tauri::command]
pub async fn plan_uninstall(
    core: State<'_, Arc<AppCore>>,
    app: AppKey,
    options: Option<UninstallChoice>,
) -> Result<PlanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.plan_uninstall(&app, options.unwrap_or_default())).await
}

#[tauri::command]
pub async fn scan_leftovers(
    core: State<'_, Arc<AppCore>>,
    removal: JobId,
) -> Result<ScanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.scan_leftovers(removal)).await
}

#[tauri::command]
pub async fn plan_cleanup(
    core: State<'_, Arc<AppCore>>,
    scan: ScanId,
    candidates: Vec<CandidateId>,
) -> Result<PlanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.plan_cleanup(scan, &candidates)).await
}

#[tauri::command]
pub async fn plan_restore(
    core: State<'_, Arc<AppCore>>,
    items: Vec<ItemId>,
) -> Result<PlanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.plan_restore(&items)).await
}

#[tauri::command]
pub async fn plan_purge(
    core: State<'_, Arc<AppCore>>,
    items: Vec<ItemId>,
) -> Result<PlanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.plan_purge(&items)).await
}

#[tauri::command]
pub async fn plan_purge_changed(
    core: State<'_, Arc<AppCore>>,
    items: Vec<ItemId>,
) -> Result<PlanView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.plan_purge_changed(&items)).await
}

#[tauri::command]
pub async fn discard_plan(core: State<'_, Arc<AppCore>>, plan: PlanId) -> Result<(), IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || {
        core.discard_plan(plan);
        Ok(())
    })
    .await
}

// ---- what changes something: each one asks the person in a native dialog first ----

/// Runs a waiting plan after the native confirmation. The window names the plan. It cannot
/// say that the person agreed: the answer is obtained in Rust, in this call.
#[tauri::command]
pub async fn run_plan(
    core: State<'_, Arc<AppCore>>,
    plan: PlanId,
) -> Result<RunOutcomeView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.run_plan(plan)).await
}

#[tauri::command]
pub async fn cancel_job(core: State<'_, Arc<AppCore>>) -> Result<bool, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || Ok(core.cancel_job())).await
}

#[tauri::command]
pub async fn rebuild_journal(
    core: State<'_, Arc<AppCore>>,
) -> Result<ConfirmedStateView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.rebuild_journal()).await
}

#[tauri::command]
pub async fn reset_sample_data(
    core: State<'_, Arc<AppCore>>,
) -> Result<ConfirmedStateView, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.reset_sample_data()).await
}

#[tauri::command]
pub async fn sample_play_restart(core: State<'_, Arc<AppCore>>) -> Result<u32, IpcError> {
    let core = Arc::clone(core.inner());
    blocking(move || core.sample_play_restart()).await
}

// ---- settings and About ----

#[tauri::command]
pub async fn get_settings(settings: State<'_, Arc<SettingsStore>>) -> Result<Settings, IpcError> {
    Ok(settings.get())
}

/// Stores the change. The frame of the window (title bar, native dialogs) then follows the
/// chosen appearance, as the page does.
#[tauri::command]
pub async fn set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: State<'_, Arc<SettingsStore>>,
    change: SettingsChange,
) -> Result<Settings, IpcError> {
    let settings = Arc::clone(settings.inner());
    let stored = blocking(move || settings.set(change)).await?;
    crate::apply_appearance(&app, stored.appearance);
    Ok(stored)
}

#[tauri::command]
pub async fn about_info<R: Runtime>(app: AppHandle<R>) -> Result<AboutInfo, IpcError> {
    let package = app.package_info();
    let version = &package.version;
    let now = spidercleaner_engine::SystemClock.now_unix_ms();
    Ok(about::info(
        // The product's name, also in a development run (whose package is "SpiderCleaner Dev").
        about::APP_NAME,
        version.major,
        version.minor,
        version.patch,
        now,
    ))
}

#[tauri::command]
pub async fn about_document<R: Runtime>(
    app: AppHandle<R>,
    document: DocumentId,
) -> Result<AboutDocument, IpcError> {
    let version = &app.package_info().version;
    about::document(
        document,
        &format!("{}.{}.{}", version.major, version.minor, version.patch),
    )
}

/// Opens one of the app's own links in the browser. The address is Rust's, not the window's.
#[tauri::command]
pub async fn open_link(link: LinkId) -> Result<(), IpcError> {
    let address = about::link_to_open(link, about::REPOSITORY_PUBLISHED)?;
    blocking(move || {
        tauri_plugin_opener::open_url(address, None::<&str>)
            .map_err(|_| IpcError::new(ErrorCode::Internal, "the link could not be opened"))
    })
    .await
}

/// Opens the page of the system's settings where a missing permission is given. The window
/// names the permission. The address is a fixed text that Rust holds. Only on macOS: the other
/// systems have no such page.
#[tauri::command]
pub async fn open_settings(gap: AccessGapId) -> Result<(), IpcError> {
    let address = settings_address(gap, cfg!(target_os = "macos"))?;
    blocking(move || {
        tauri_plugin_opener::open_url(address, None::<&str>)
            .map_err(|_| IpcError::new(ErrorCode::Internal, "the settings could not be opened"))
    })
    .await
}

/// The address `open_settings` opens, or the refusal on a system that has no such page.
fn settings_address(gap: AccessGapId, macos: bool) -> Result<&'static str, IpcError> {
    if !macos {
        return Err(IpcError::new(
            ErrorCode::LinkUnavailable,
            "this system has no such page in its settings",
        ));
    }
    Ok(spidercleaner_platform::AccessGap::from(gap).settings_url())
}

// ---- updates ----

#[tauri::command]
pub async fn update_state(updater: State<'_, Arc<Updater>>) -> Result<UpdateStateView, IpcError> {
    Ok(updater.state())
}

#[tauri::command]
pub async fn update_check(updater: State<'_, Arc<Updater>>) -> Result<UpdateStateView, IpcError> {
    updater.check()
}

#[tauri::command]
pub async fn update_download(
    updater: State<'_, Arc<Updater>>,
) -> Result<UpdateStateView, IpcError> {
    updater.download()
}

/// Installs the downloaded update and restarts. Only the person starts this, from the
/// "Restart to update" button. It is refused while a job runs.
#[tauri::command]
pub async fn update_restart(updater: State<'_, Arc<Updater>>) -> Result<(), IpcError> {
    let updater = Arc::clone(updater.inner());
    blocking(move || updater.restart()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};

    // ---- the commands through Tauri's IPC, on the mock runtime ----

    use crate::dto::COMMANDS;
    use crate::{
        consent::fake::FakeConsent,
        core_state::CoreParts,
        events::fake::Recorded,
        updater::{UpdateBackend, UpdateFailed, UpdaterParts},
    };
    use serde_json::{Value, json};
    use tauri::Manager;

    /// A backend that must never be asked: these tests run where the gate says no.
    struct NeverAsked;

    impl UpdateBackend for NeverAsked {
        fn check(&self) -> Result<Option<String>, UpdateFailed> {
            panic!("the updater was asked in a build that may not update")
        }
        fn download(&self, _: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), UpdateFailed> {
            panic!("the updater was asked in a build that may not update")
        }
        fn install(&self) -> Result<(), UpdateFailed> {
            panic!("the updater was asked in a build that may not update")
        }
        fn restart(&self) {
            panic!("the updater was asked in a build that may not update")
        }
    }

    struct Ipc {
        app: tauri::App<tauri::test::MockRuntime>,
        consent: Arc<FakeConsent>,
        core: Arc<AppCore>,
        /// Closes the engine before the temp folder goes: the app keeps the state it manages.
        _close: CloseAtDrop,
        /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
        /// into it is open.
        _tmp: tempfile::TempDir,
    }

    /// Tauri does not give its managed state back when a test app is dropped, so the engine
    /// of a test stayed open to the end of the test program and its temp folder stayed
    /// behind on Windows (eleven folders a run). This lets go of the engine by hand.
    struct CloseAtDrop(Arc<AppCore>);

    impl Drop for CloseAtDrop {
        fn drop(&mut self) {
            self.0.test_close();
        }
    }

    /// The app as `run` builds it, with the state of a development run in a temp folder and a
    /// consent that answers `answer`. Only where a test folder can be made.
    fn ipc(answer: bool) -> Ipc {
        ipc_on(crate::configure(tauri::test::mock_builder()), answer)
    }

    /// The same on a builder of the caller's choice.
    fn ipc_on(builder: tauri::Builder<tauri::test::MockRuntime>, answer: bool) -> Ipc {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let data = base.join(DEV_IDENTIFIER);
        let consent = FakeConsent::says(answer);
        let events = Arc::new(Recorded::default());
        let clock = Arc::new(spidercleaner_engine::SystemClock);
        let safety = BuildSafety::current(DEV_IDENTIFIER);
        let settings = Arc::new(SettingsStore::open(&base.join("config"), &data));
        let core = AppCore::start(CoreParts {
            safety: safety.clone(),
            app_data_dir: data,
            system_dirs: None,
            consent: Arc::clone(&consent) as Arc<dyn crate::consent::Consent>,
            events: Arc::clone(&events) as Arc<dyn crate::events::Events>,
            clock: clock.clone(),
        });
        let slot = Arc::clone(&core);
        let updater = Updater::new(UpdaterParts {
            allowed: safety.may_act_on_real_roots(),
            backend: Arc::new(NeverAsked),
            settings: Arc::clone(&settings),
            events,
            clock,
            hold_job_slot: Arc::new(move || {
                slot.hold_for_restart()
                    .map(|held| Box::new(held) as crate::updater::HeldJobSlot)
            }),
            spawn: Arc::new(|work| work()),
        });
        // A development run in every way: its identifier, and the web view's data in `tmp`.
        let app = builder.build(crate::test_app::context()).unwrap();
        app.manage(Arc::clone(&core));
        app.manage(updater);
        app.manage(settings);
        crate::test_app::open_main_window(&app, &base);
        Ipc {
            _tmp: tmp,
            _close: CloseAtDrop(Arc::clone(&core)),
            app,
            consent,
            core,
        }
    }

    impl Ipc {
        /// What the window gets: the resolved value, or what the call rejects with.
        fn call(&self, command: &str, args: Value) -> Result<Value, Value> {
            self.invoke(command, args)
                .map(|body| body.deserialize::<Value>().unwrap())
        }

        /// The bytes of an answer that is not JSON. A JSON answer is a failure here.
        fn call_raw(&self, command: &str, args: Value) -> Result<Vec<u8>, Value> {
            self.invoke(command, args).map(|body| match body {
                tauri::ipc::InvokeResponseBody::Raw(bytes) => bytes,
                tauri::ipc::InvokeResponseBody::Json(text) => {
                    panic!("{command} answered with JSON: {text}")
                }
            })
        }

        fn invoke(
            &self,
            command: &str,
            args: Value,
        ) -> Result<tauri::ipc::InvokeResponseBody, Value> {
            let window = self.app.get_webview_window(crate::MAIN_WINDOW).unwrap();
            tauri::test::get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: command.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    // The address of the app's own page, as each system writes it.
                    url: if cfg!(windows) {
                        "http://tauri.localhost"
                    } else {
                        "tauri://localhost"
                    }
                    .parse()
                    .unwrap(),
                    body: tauri::ipc::InvokeBody::Json(args),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                },
            )
        }

        fn calendar(&self) -> Value {
            let apps = self.call("list_apps", json!({})).unwrap();
            apps["apps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|app| app["name"] == "Brightmere Calendar")
                .unwrap()["key"]
                .clone()
        }
    }

    #[test]
    fn every_command_of_the_contract_has_a_handler_the_window_may_call() {
        let ipc = ipc(false);
        for command in COMMANDS {
            match ipc.call(command, json!({})) {
                Ok(_) => {}
                // Refused by the handler, with the error type of the contract.
                Err(Value::Object(error)) => {
                    assert!(error["code"].is_string(), "{command}: {error:?}");
                    assert!(error["message"].is_string(), "{command}");
                    assert!(error.contains_key("detail"), "{command}");
                }
                // The handler was found and wants an argument that was not sent.
                Err(Value::String(text)) => {
                    assert!(text.contains("invalid args"), "{command}: {text}");
                }
                Err(other) => panic!("{command}: {other}"),
            }
        }
        // Nothing was confirmed along the way, so nothing was changed.
        assert!(ipc.core.list_history(10).unwrap().jobs.is_empty());
    }

    #[test]
    fn the_window_can_call_nothing_but_the_apps_own_commands() {
        let ipc = ipc(true);
        for command in [
            "plugin:dialog|message",
            "plugin:dialog|ask",
            "plugin:dialog|confirm",
            "plugin:updater|check",
            "plugin:updater|download_and_install",
            "plugin:opener|open_url",
            "plugin:opener|open_path",
            "plugin:event|emit",
            "plugin:window|close",
            "confirm_plan",
            "run_plan_confirmed",
            "apply",
        ] {
            let refused = ipc
                .call(
                    command,
                    json!({"url": "https://example.com", "message": "x"}),
                )
                .unwrap_err();
            let text = refused.as_str().unwrap_or_default().to_lowercase();
            assert!(
                text.contains("not allowed") || text.contains("not found"),
                "{command}: {refused}"
            );
        }
        assert_eq!(ipc.consent.count(), 0);
    }

    #[test]
    fn the_window_cannot_say_that_the_person_agreed() {
        let ipc = ipc(false);
        let plan = ipc
            .call("plan_uninstall", json!({"app": ipc.calendar()}))
            .unwrap();
        let id = plan["id"].clone();
        // Whatever the window adds to the call, the answer is the one Rust obtained: no.
        let outcome = ipc
            .call(
                "run_plan",
                json!({
                    "plan": id,
                    "confirmed": true,
                    "confirm": true,
                    "consent": true,
                    "force": true,
                    "skipConfirmation": true,
                    "digest": plan["digest"],
                    "answer": "yes"
                }),
            )
            .unwrap();
        assert_eq!(outcome, json!({"status": "declined", "plan": id}));
        assert_eq!(ipc.consent.count(), 1);
        assert!(ipc.core.list_history(10).unwrap().jobs.is_empty());
        assert!(
            ipc.call("list_apps", json!({})).unwrap()["apps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|app| app["name"] == "Brightmere Calendar")
        );
        // The declined plan is gone. Sending it again with a "yes" starts nothing.
        let again = ipc
            .call("run_plan", json!({"plan": id, "confirmed": true}))
            .unwrap_err();
        assert_eq!(again["code"], "unknown-plan");
        assert_eq!(ipc.consent.count(), 1);

        // The same for the reset.
        let outcome = ipc
            .call("reset_sample_data", json!({"confirmed": true}))
            .unwrap();
        assert_eq!(outcome, json!({"status": "declined"}));
        assert_eq!(ipc.consent.count(), 2);
        // A journal that is whole needs no new one: nothing is asked and nothing is set aside.
        let outcome = ipc
            .call("rebuild_journal", json!({"confirmed": true}))
            .unwrap();
        assert_eq!(outcome["status"], "done");
        assert_eq!(ipc.consent.count(), 2);
    }

    #[test]
    fn the_window_cannot_start_a_new_journal_without_the_persons_yes() {
        // Make a journal first: uninstall and move the leftovers, with a yes.
        let ipc = ipc(true);
        let plan = ipc
            .call("plan_uninstall", json!({"app": ipc.calendar()}))
            .unwrap();
        let done = ipc.call("run_plan", json!({"plan": plan["id"]})).unwrap();
        let scan = ipc
            .call("scan_leftovers", json!({"removal": done["result"]["job"]}))
            .unwrap();
        let chosen: Vec<Value> = scan["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["selectable"] == true)
            .map(|c| c["id"].clone())
            .collect();
        let plan = ipc
            .call(
                "plan_cleanup",
                json!({"scan": scan["id"], "candidates": chosen}),
            )
            .unwrap();
        ipc.call("run_plan", json!({"plan": plan["id"]})).unwrap();

        // Damage it. "Check again" finds that.
        let state = ipc.call("app_state", json!({})).unwrap();
        let journal = std::path::Path::new(state["engine"]["sandboxPath"].as_str().unwrap())
            .join("data/recovery/journal.jsonl");
        let mut bytes = std::fs::read(&journal).unwrap();
        let in_line_two = bytes.iter().position(|b| *b == b'\n').unwrap() + 10;
        bytes[in_line_two] ^= 1;
        std::fs::write(&journal, &bytes).unwrap();
        let state = ipc.call("refresh_state", json!({})).unwrap();
        assert_eq!(state["engine"]["journalDamaged"], 2);

        // The person says no. Whatever the window adds, nothing happens.
        ipc.consent.set(|_| false);
        let asked = ipc.consent.count();
        let outcome = ipc
            .call(
                "rebuild_journal",
                json!({"confirmed": true, "confirm": true, "force": true, "answer": "yes"}),
            )
            .unwrap();
        assert_eq!(outcome, json!({"status": "declined"}));
        assert_eq!(ipc.consent.count(), asked + 1);
        assert_eq!(ipc.consent.last().title, "Start a new recovery journal?");
        assert_eq!(std::fs::read(&journal).unwrap(), bytes);
        let state = ipc.call("app_state", json!({})).unwrap();
        assert_eq!(state["engine"]["journalDamaged"], 2);
        assert_eq!(state["job"], Value::Null);

        // After a yes the journal is new and the answer is the new state.
        ipc.consent.set(|_| true);
        let outcome = ipc.call("rebuild_journal", json!({})).unwrap();
        assert_eq!(outcome["status"], "done");
        assert_eq!(outcome["state"]["engine"]["journalDamaged"], Value::Null);
        assert_eq!(ipc.consent.count(), asked + 2);
    }

    #[test]
    fn a_purge_of_more_items_than_a_dialog_names_is_refused_through_the_ipc() {
        let ipc = ipc(true);
        let many: Vec<String> = (1..=13).map(|n| format!("{n:032x}")).collect();
        for command in ["plan_purge", "plan_purge_changed"] {
            assert_eq!(
                ipc.call(command, json!({"items": many})).unwrap_err(),
                json!({
                    "code": "too-many-items",
                    "message": "more items than one confirmation can name",
                    "detail": "12"
                }),
                "{command}"
            );
        }
        assert_eq!(ipc.consent.count(), 0);
    }

    /// A test app lets go of its engine when the test ends, so nothing holds the temp folder
    /// and it can be removed (on Windows an open handle keeps a folder in place).
    #[test]
    fn a_test_app_closes_its_engine_and_leaves_no_temp_folder() {
        let ipc = ipc(true);
        let folder = ipc._tmp.path().to_path_buf();
        let core = Arc::clone(&ipc.core);
        assert!(matches!(
            core.state().engine,
            crate::dto::EngineStateView::Sample { .. }
        ));
        assert!(folder.is_dir());
        drop(ipc);
        assert!(matches!(
            core.state().engine,
            crate::dto::EngineStateView::Unavailable { .. }
        ));
        assert!(!folder.exists(), "{} stayed behind", folder.display());
    }

    /// The last window closes twice: while a confirmation is open, and when nothing is going
    /// on. The first time the app must refuse to exit and say why. On Tauri's mock runtime,
    /// with the handler the app really registers for exit requests.
    ///
    /// The mock runtime does not hand a close request to the window's own handler, so the
    /// refusal to close the window is not seen here. Both handlers ask the same
    /// `must_stay_open`, which has its own test in `core_state`.
    #[test]
    fn the_app_does_not_exit_while_a_job_runs_or_a_dialog_is_open() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let Ipc {
            _tmp,
            _close,
            app,
            consent,
            core,
            // Without the setup hook: the event loop would run it and open a second window.
        } = ipc_on(crate::wire(tauri::test::mock_builder()), true);
        let window = app.get_webview_window(crate::MAIN_WINDOW).unwrap();
        let handle = app.handle().clone();
        let ended = Arc::new(AtomicBool::new(false));
        // The second window keeps its web view data in the temp folder too.
        let second_webview = _tmp.path().join("webview-last");

        // The mock runtime handles a close as an event only while its loop runs, and only
        // when it comes from another thread. The loop looks for work once a second, so this
        // thread gives it time.
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let requests = {
            let (consent, core, ended) =
                (Arc::clone(&consent), Arc::clone(&core), Arc::clone(&ended));
            std::thread::spawn(move || {
                wait(1500);
                // 1. A confirmation is open and the last window goes: the exit is refused and
                //    the person is told why.
                let confirming = core.test_take_slot().unwrap();
                window.close().unwrap();
                wait(2500);
                let told = consent.told.lock().unwrap().clone();
                let still_running = !ended.load(Ordering::SeqCst);
                // 2. Nothing is going on: the next window that closes ends the app.
                drop(confirming);
                tauri::WebviewWindowBuilder::new(&handle, "last", Default::default())
                    .data_directory(second_webview)
                    .build()
                    .unwrap()
                    .close()
                    .unwrap();
                (told, still_running)
            })
        };
        // Returns when an exit request was not refused.
        let exit_code = app.run_return(crate::on_run_event);
        ended.store(true, Ordering::SeqCst);
        let (told, still_running) = requests.join().unwrap();
        assert_eq!(exit_code, 0);
        assert!(still_running, "the app exited while the slot was taken");
        assert_eq!(told, [crate::consent::JOB_STILL_RUNNING]);
        // The second exit was not refused, so nothing more was said.
        assert_eq!(consent.told.lock().unwrap().len(), 1);
        assert!(!core.must_stay_open());
    }

    #[test]
    fn a_confirmed_plan_runs_through_the_ipc_and_answers_in_the_shape_of_the_contract() {
        let ipc = ipc(true);
        let key = ipc.calendar();
        let plan = ipc.call("plan_uninstall", json!({"app": key})).unwrap();
        assert_eq!(plan["kind"], "uninstall");
        assert_eq!(plan["actions"][0]["type"], "native-uninstall");
        let outcome = ipc.call("run_plan", json!({"plan": plan["id"]})).unwrap();
        assert_eq!(outcome["status"], "finished");
        let result = &outcome["result"];
        assert_eq!(result["kind"], "uninstall");
        assert_eq!(result["verifiedRemoved"], true);
        assert_eq!(result["outcome"], "completed");
        assert_eq!(result["app"]["key"], key);
        assert_eq!(ipc.consent.count(), 1);

        let removals = ipc.call("list_removals", json!({})).unwrap();
        assert_eq!(removals["removed"][0]["canScan"], true);
        let scan = ipc
            .call("scan_leftovers", json!({"removal": result["job"]}))
            .unwrap();
        assert!(!scan["candidates"].as_array().unwrap().is_empty());
        // No file identity leaves Rust.
        let text = scan.to_string();
        for field in ["\"ino\"", "\"dev\"", "fingerprint", "identity\":{"] {
            assert!(!text.contains(field), "{field}");
        }
        let state = ipc.call("app_state", json!({})).unwrap();
        assert_eq!(state["engine"]["mode"], "sample");
        assert_eq!(state["job"], Value::Null);
        assert_eq!(ipc.call("cancel_job", json!({})).unwrap(), json!(false));
        assert_eq!(
            ipc.call("discard_plan", json!({"plan": plan["id"]}))
                .unwrap(),
            Value::Null
        );
    }

    #[test]
    fn an_icon_comes_through_the_ipc_as_bytes_and_no_icon_as_an_empty_answer() {
        let ipc = ipc(true);
        let calendar = ipc.calendar();
        let icon = ipc.call_raw("app_icon", json!({"app": calendar})).unwrap();
        assert!(icon.starts_with(b"<svg xmlns="), "{icon:?}");
        assert!(icon.ends_with(b"</svg>"));
        assert_eq!(ipc.core.icon_reads(), 1);
        // The same bytes again, from memory.
        assert_eq!(
            ipc.call_raw("app_icon", json!({"app": calendar})).unwrap(),
            icon
        );
        assert_eq!(ipc.core.icon_reads(), 1);

        // SpiderCleaner's own row: the PNG this build carries.
        let apps = ipc.call("list_apps", json!({})).unwrap();
        let key_of = |name: &str| {
            apps["apps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|app| app["name"] == name)
                .unwrap()["key"]
                .clone()
        };
        let own = ipc
            .call_raw("app_icon", json!({"app": key_of("SpiderCleaner")}))
            .unwrap();
        assert_eq!(own, include_bytes!("../icons/128x128.png"));
        assert_eq!(&own[..8], [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

        // No icon is an empty answer, not an error: the sample without one, an application
        // nobody knows.
        let none = ipc
            .call_raw("app_icon", json!({"app": key_of("Maplewick Print Driver")}))
            .unwrap();
        assert!(none.is_empty());
        let mut unknown = calendar.clone();
        unknown["id"] = json!("com.example.not-installed");
        assert!(
            ipc.call_raw("app_icon", json!({"app": unknown}))
                .unwrap()
                .is_empty()
        );
        // Still there after the uninstall.
        let plan = ipc
            .call("plan_uninstall", json!({"app": calendar}))
            .unwrap();
        ipc.call("run_plan", json!({"plan": plan["id"]})).unwrap();
        assert_eq!(
            ipc.call_raw("app_icon", json!({"app": calendar})).unwrap(),
            icon
        );
        // An argument that is not a key is refused before the state is asked: a text where
        // the key belongs, and an argument of another name. What a key that holds a path
        // gets is the next test.
        let reads = ipc.core.icon_reads();
        for bad in [json!({"app": "/Applications/X.app"}), json!({"path": "/x"})] {
            assert!(ipc.invoke("app_icon", bad).unwrap_err().is_string());
        }
        assert_eq!(ipc.core.icon_reads(), reads);
        // Reading icons asked nobody anything but the one uninstall.
        assert_eq!(ipc.consent.count(), 1);
    }

    /// What this proves: a key of the right shape whose identifier is a path is taken as an
    /// identifier. It goes to the adapter once, the adapter looks it up among the
    /// applications it knows, finds none and answers "no icon". What it does not prove: that
    /// the adapter of a real system opens no file for such a key. Here the adapter is the
    /// made-up system. Each real adapter has its own tests for that.
    #[test]
    fn a_key_whose_identifier_is_a_path_is_looked_up_as_an_identifier_and_has_no_icon() {
        let ipc = ipc(true);
        let calendar = ipc.calendar();
        // The list was read: the adapter knows its applications. No icon was asked for yet.
        assert_eq!(ipc.core.icon_reads(), 0);
        let mut asked = 0;
        for source in spidercleaner_core::InstallSource::ALL {
            for scope in ["current-user", "machine"] {
                for id in ["/etc/passwd", "C:\\Windows\\win.ini", "../../x"] {
                    let key = json!({"source": source, "scope": scope, "id": id});
                    // Well-formed: the same text is a key for Rust.
                    let parsed: AppKey = serde_json::from_value(key.clone()).unwrap();
                    assert_eq!(parsed.id.as_str(), id);
                    let body = ipc.call_raw("app_icon", json!({"app": key})).unwrap();
                    assert!(body.is_empty(), "{source:?} {scope} {id}: {body:?}");
                    // It reached the adapter, once, and was not kept as an answer.
                    asked += 1;
                    assert_eq!(ipc.core.icon_reads(), asked, "{source:?} {scope} {id}");
                }
            }
        }
        assert_eq!(asked, 9 * 2 * 3);
        // The adapter still answers for what it knows, and nobody was asked anything.
        assert!(
            !ipc.call_raw("app_icon", json!({"app": calendar}))
                .unwrap()
                .is_empty()
        );
        assert_eq!(ipc.consent.count(), 0);
        assert!(ipc.core.waiting_plans().is_empty());
    }

    #[test]
    fn a_size_and_the_data_come_through_the_ipc_in_the_shape_of_the_contract() {
        let ipc = ipc(true);
        let calendar = ipc.calendar();
        let size = ipc.call("app_size", json!({"app": calendar})).unwrap();
        assert_eq!(size, json!({"bytes": 58_139_604, "complete": true}));
        assert_eq!(ipc.core.size_reads(), 1);
        // The same again, from memory.
        assert_eq!(
            ipc.call("app_size", json!({"app": calendar})).unwrap(),
            size
        );
        assert_eq!(ipc.core.size_reads(), 1);

        let apps = ipc.call("list_apps", json!({})).unwrap();
        let key_of = |name: &str| {
            apps["apps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|app| app["name"] == name)
                .unwrap()["key"]
                .clone()
        };
        // "More than", and "not known": answers, not errors.
        assert_eq!(
            ipc.call("app_size", json!({"app": key_of("Fennick Terminal")}))
                .unwrap(),
            json!({"bytes": 71_556_283, "complete": false})
        );
        let not_known = json!({"bytes": null, "complete": true});
        assert_eq!(
            ipc.call("app_size", json!({"app": key_of("Maplewick Print Driver")}))
                .unwrap(),
            not_known
        );
        let mut unknown = calendar.clone();
        unknown["id"] = json!("com.example.not-installed");
        assert_eq!(
            ipc.call("app_size", json!({"app": unknown})).unwrap(),
            not_known
        );

        // The data it keeps: the four fields, whatever the state.
        let data = ipc.call("app_data", json!({"app": calendar})).unwrap();
        let fields: Vec<&String> = data.as_object().unwrap().keys().collect();
        assert_eq!(fields, ["complete", "places", "state", "totalBytes"]);
        if cfg!(windows) {
            assert_eq!(
                data,
                json!({"state": "unsupported", "places": [], "totalBytes": 0, "complete": true})
            );
        } else {
            assert_eq!(data["state"], "measured");
            let places = data["places"].as_array().unwrap();
            assert!(!places.is_empty());
            let mut total = 0;
            let mut not_measured = 0;
            for place in places {
                let fields: Vec<&String> = place.as_object().unwrap().keys().collect();
                assert_eq!(fields, ["bytes", "displayPath", "entries"]);
                let path = place["displayPath"].as_str().unwrap();
                assert!(path.starts_with('~'));
                // A container of macOS is named and never opened: both numbers are null.
                // Every other place has both.
                if path.starts_with("~/Library/Containers/") {
                    assert!(place["bytes"].is_null() && place["entries"].is_null());
                    not_measured += 1;
                } else {
                    assert!(place["entries"].is_u64());
                    total += place["bytes"].as_u64().unwrap();
                }
            }
            assert_eq!(data["totalBytes"], json!(total));
            assert_eq!(not_measured, usize::from(cfg!(target_os = "macos")));
            assert_eq!(data["complete"], json!(not_measured == 0));
        }
        // No path below the root, no identity and no identifier of a candidate leaves Rust.
        let text = data.to_string();
        for field in [
            "\"path\"",
            "\"id\"",
            "\"ino\"",
            "\"dev\"",
            "fingerprint",
            "place\":",
        ] {
            assert!(!text.contains(field), "{field}");
        }
        let gone = json!({"state": "gone", "places": [], "totalBytes": 0, "complete": true});
        assert_eq!(ipc.call("app_data", json!({"app": unknown})).unwrap(), gone);

        // After the uninstall: no size, and nothing said about its data.
        let plan = ipc
            .call("plan_uninstall", json!({"app": calendar}))
            .unwrap();
        ipc.call("run_plan", json!({"plan": plan["id"]})).unwrap();
        assert_eq!(
            ipc.call("app_size", json!({"app": calendar})).unwrap(),
            not_known
        );
        assert_eq!(
            ipc.call("app_data", json!({"app": calendar})).unwrap(),
            gone
        );
        // An argument that is not a key is refused before the state is asked.
        let (sizes, datas) = (ipc.core.size_reads(), ipc.core.data_reads());
        for command in ["app_size", "app_data"] {
            for bad in [json!({"app": "/Applications/X.app"}), json!({"path": "/x"})] {
                assert!(ipc.invoke(command, bad).unwrap_err().is_string());
            }
        }
        assert_eq!(
            (ipc.core.size_reads(), ipc.core.data_reads()),
            (sizes, datas)
        );
        // Measuring asked nobody anything but the one uninstall.
        assert_eq!(ipc.consent.count(), 1);
    }

    /// What this proves: a key of the right shape whose identifier is a path is taken as an
    /// identifier. The adapter and the engine look it up among the applications they know and
    /// find none: "not known" and "gone". What it does not prove: that the adapter of a real
    /// system opens no file for such a key. Each real adapter has its own tests for that.
    #[test]
    fn a_key_whose_identifier_is_a_path_has_no_size_and_no_data() {
        let ipc = ipc(true);
        let calendar = ipc.calendar();
        let not_known = json!({"bytes": null, "complete": true});
        let gone = json!({"state": "gone", "places": [], "totalBytes": 0, "complete": true});
        let mut asked = 0;
        for source in spidercleaner_core::InstallSource::ALL {
            for scope in ["current-user", "machine"] {
                for id in ["/etc/passwd", "C:\\Windows\\win.ini", "../../x"] {
                    let key = json!({"source": source, "scope": scope, "id": id});
                    let parsed: AppKey = serde_json::from_value(key.clone()).unwrap();
                    assert_eq!(parsed.id.as_str(), id);
                    let size = ipc.call("app_size", json!({"app": key})).unwrap();
                    assert_eq!(size, not_known, "{source:?} {scope} {id}");
                    let data = ipc.call("app_data", json!({"app": key})).unwrap();
                    assert_eq!(data, gone, "{source:?} {scope} {id}");
                    // Each reached the adapter and the engine once, and was not kept.
                    asked += 1;
                    assert_eq!(ipc.core.size_reads(), asked, "{source:?} {scope} {id}");
                    assert_eq!(ipc.core.data_reads(), asked, "{source:?} {scope} {id}");
                }
            }
        }
        assert_eq!(asked, 9 * 2 * 3);
        // What is known still answers, and nobody was asked anything.
        assert!(ipc.call("app_size", json!({"app": calendar})).unwrap()["bytes"].is_u64());
        assert_ne!(
            ipc.call("app_data", json!({"app": calendar})).unwrap()["state"],
            "gone"
        );
        assert_eq!(ipc.consent.count(), 0);
        assert!(ipc.core.waiting_plans().is_empty());
    }

    #[test]
    fn a_refusal_is_the_error_of_the_contract() {
        let ipc = ipc(true);
        assert_eq!(
            ipc.call("list_history", json!({"limit": 0})).unwrap_err(),
            json!({
                "code": "bad-argument",
                "message": "the limit is from 1 to 500",
                "detail": null
            })
        );
        let refused = ipc.call("plan_restore", json!({"items": []})).unwrap_err();
        assert_eq!(refused["code"], "nothing-selected");
        let refused = ipc
            .call(
                "run_plan",
                json!({"plan": "00000000000000000000000000000001"}),
            )
            .unwrap_err();
        assert_eq!(refused["code"], "unknown-plan");
        // An ID that is not one never reaches the state.
        assert!(
            ipc.call("run_plan", json!({"plan": "../../etc"}))
                .unwrap_err()
                .is_string()
        );
        // A development build does not update itself, and the backend is never asked.
        for command in ["update_check", "update_download", "update_restart"] {
            let refused = ipc.call(command, json!({})).unwrap_err();
            assert_eq!(refused["code"], "update-unavailable", "{command}");
        }
        assert_eq!(
            ipc.call("update_state", json!({})).unwrap(),
            json!({"state": "unsupported", "reason": "development-build"})
        );
    }

    #[test]
    fn settings_and_about_through_the_ipc() {
        let ipc = ipc(true);
        let defaults = json!({"automaticUpdates": true, "appearance": "system"});
        assert_eq!(ipc.call("get_settings", json!({})).unwrap(), defaults);
        let changed = ipc
            .call("set_settings", json!({"change": {"appearance": "dark"}}))
            .unwrap();
        assert_eq!(
            changed,
            json!({"automaticUpdates": true, "appearance": "dark"})
        );
        assert_eq!(ipc.call("get_settings", json!({})).unwrap(), changed);
        let empty = ipc.call("set_settings", json!({"change": {}})).unwrap_err();
        assert_eq!(empty["code"], "bad-argument");
        // A field the contract does not have is refused, not ignored.
        assert!(
            ipc.call("set_settings", json!({"change": {"telemetry": true}}))
                .is_err()
        );

        let about = ipc.call("about_info", json!({})).unwrap();
        assert_eq!(about["name"], "SpiderCleaner");
        assert_eq!(about["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(about["tagline"], Value::Null);
        assert_eq!(about["licenseName"], "MIT");
        assert_eq!(
            about["links"],
            json!([
                "help", "feedback", "website", "source", "privacy", "releases"
            ])
        );
        assert_eq!(
            about["documents"],
            json!(["license", "whats-new", "third-party"])
        );
        let now = spidercleaner_engine::SystemClock.now_unix_ms();
        assert_eq!(about["year"], json!(about::year_of(now)));

        let license = ipc
            .call("about_document", json!({"document": "license"}))
            .unwrap();
        assert!(license["text"].as_str().unwrap().starts_with("MIT License"));
        let notices = ipc
            .call("about_document", json!({"document": "third-party"}))
            .unwrap();
        assert!(
            notices["text"]
                .as_str()
                .unwrap()
                .starts_with("Third-party notices for SpiderCleaner")
        );
        // A text the app does not know is refused by its name.
        assert!(
            ipc.call("about_document", json!({"document": "readme"}))
                .is_err()
        );
        // The links lead somewhere now, so a test must not ask for one: `open_link` would open
        // the browser of the machine the test runs on. What a link opens, and the refusal while
        // the switch is off, are tested in `about.rs` without the opener. An address is never
        // accepted: it is refused as an argument, before anything is opened.
        assert!(
            ipc.call("open_link", json!({"link": "https://example.com"}))
                .unwrap_err()
                .is_string()
        );
    }

    /// The arguments of every command, read from this file.
    fn signatures() -> Vec<(String, Vec<(String, String)>)> {
        let source = include_str!("commands.rs");
        let marker = ["#[tauri", "command]"].join("::");
        let mut out = Vec::new();
        for part in source.split(marker.as_str()).skip(1) {
            let rest = part.trim_start();
            let rest = rest
                .strip_prefix("pub async fn ")
                .or_else(|| rest.strip_prefix("pub fn "))
                .expect("a command is a public function");
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let open = rest.find('(').unwrap();
            let close = rest.find(") ->").expect("a command returns a value");
            let mut arguments = Vec::new();
            for argument in rest[open + 1..close].split(",\n") {
                let argument = argument.trim().trim_end_matches(',');
                if argument.is_empty() {
                    continue;
                }
                // One line can hold two short arguments.
                for one in split_arguments(argument) {
                    let (arg, ty) = one.split_once(':').unwrap();
                    arguments.push((arg.trim().to_owned(), ty.trim().to_owned()));
                }
            }
            out.push((name, arguments));
        }
        out
    }

    /// Splits `a: A<'_, B<C>>, b: D` at the commas that are not inside angle brackets.
    fn split_arguments(text: &str) -> Vec<String> {
        let mut depth = 0;
        let mut parts = vec![String::new()];
        for c in text.chars() {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(String::new());
                    continue;
                }
                _ => {}
            }
            parts.last_mut().unwrap().push(c);
        }
        parts.retain(|part| !part.trim().is_empty());
        parts
    }

    #[test]
    fn no_command_takes_an_answer_a_path_an_address_or_a_text() {
        let signatures = signatures();
        let names: Vec<&str> = signatures.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, COMMANDS, "every command is in this file, in order");

        // What Tauri hands in by itself, and the only types the window may send.
        let from_tauri = [
            "AppHandle<R>",
            "State<'_, Arc<AppCore>>",
            "State<'_, Arc<SettingsStore>>",
            "State<'_, Arc<Updater>>",
        ];
        let from_window = [
            "AppKey",
            "JobId",
            "ScanId",
            "PlanId",
            "Vec<CandidateId>",
            "Vec<ItemId>",
            "u32",
            "SettingsChange",
            "DocumentId",
            "LinkId",
            "Option<UninstallChoice>",
            "AccessGapId",
        ];
        let mut sent: Vec<(String, String, String)> = Vec::new();
        for (command, arguments) in &signatures {
            for (name, ty) in arguments {
                if from_tauri.contains(&ty.as_str()) {
                    continue;
                }
                assert!(
                    from_window.contains(&ty.as_str()),
                    "{command} takes {name}: {ty}"
                );
                sent.push((command.clone(), name.clone(), ty.clone()));
            }
        }
        let sent: Vec<(&str, &str, &str)> = sent
            .iter()
            .map(|(c, n, t)| (c.as_str(), n.as_str(), t.as_str()))
            .collect();
        // The whole list. No bool, no String, no number but the limit of the history.
        assert_eq!(
            sent,
            [
                ("list_history", "limit", "u32"),
                ("app_detail", "app", "AppKey"),
                ("app_icon", "app", "AppKey"),
                ("app_size", "app", "AppKey"),
                ("app_data", "app", "AppKey"),
                ("plan_uninstall", "app", "AppKey"),
                ("plan_uninstall", "options", "Option<UninstallChoice>"),
                ("scan_leftovers", "removal", "JobId"),
                ("plan_cleanup", "scan", "ScanId"),
                ("plan_cleanup", "candidates", "Vec<CandidateId>"),
                ("plan_restore", "items", "Vec<ItemId>"),
                ("plan_purge", "items", "Vec<ItemId>"),
                ("plan_purge_changed", "items", "Vec<ItemId>"),
                ("discard_plan", "plan", "PlanId"),
                ("run_plan", "plan", "PlanId"),
                ("set_settings", "change", "SettingsChange"),
                ("about_document", "document", "DocumentId"),
                ("open_link", "link", "LinkId"),
                ("open_settings", "gap", "AccessGapId"),
            ]
        );
        // The steps that need a native confirmation take a plan ID or nothing at all.
        for (command, arguments) in &signatures {
            if ["run_plan", "rebuild_journal", "reset_sample_data"].contains(&command.as_str()) {
                let from_window: Vec<&str> = arguments
                    .iter()
                    .filter(|(_, ty)| !from_tauri.contains(&ty.as_str()))
                    .map(|(name, _)| name.as_str())
                    .collect();
                let expected: &[&str] = if command == "run_plan" {
                    &["plan"]
                } else {
                    &[]
                };
                assert_eq!(from_window, expected, "{command}");
            }
        }
        // And the settings change, the one object the window sends, has no such field either.
        let change = include_str!("dto.rs")
            .split_once("pub struct SettingsChange {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(fields, _)| fields.to_owned())
            .unwrap();
        let fields: Vec<&str> = change
            .lines()
            .filter_map(|line| line.trim().strip_prefix("pub "))
            .collect();
        assert_eq!(
            fields,
            [
                "automatic_updates: Option<bool>,",
                "appearance: Option<Appearance>,"
            ]
        );
        // The choice for an uninstall is one yes or no. It names no package and no path.
        let choice = include_str!("dto.rs")
            .split_once("pub struct UninstallChoice {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(fields, _)| fields.to_owned())
            .unwrap();
        let fields: Vec<&str> = choice
            .lines()
            .filter_map(|line| line.trim().strip_prefix("pub "))
            .collect();
        assert_eq!(fields, ["remove_system_settings: bool,"]);
    }

    #[test]
    fn the_settings_page_is_a_fixed_address_and_only_on_macos() {
        for gap in [
            AccessGapId::MacAppManagement,
            AccessGapId::MacFullDiskAccess,
        ] {
            let address = settings_address(gap, true).unwrap();
            assert!(address.starts_with("x-apple.systempreferences:"));
            assert_eq!(
                settings_address(gap, false).unwrap_err().code,
                ErrorCode::LinkUnavailable
            );
        }
    }
}
