//! The SpiderCleaner desktop app: a window on the web UI, and the app layer of
//! `docs/architecture.md`, section 12, between that window and the engine.
//!
//! - A development build (identifier ending in `.dev`) runs the engine on made-up applications
//!   in a test folder below its own data folder. It never reads or changes a real application
//!   or a real user folder.
//! - A release build under the released identifier runs the engine on this computer, with the
//!   adapter of its system (`system_mode`, a module that exists in release builds only). Any
//!   other build has no way to a real application or a real user folder.
//! - Every step that changes something is confirmed in a native dialog that Rust opens and
//!   fills from its own data (`consent`). The window passes IDs.
//!
//! The test below is the gate for this crate. In a debug build it must fail to compile: the
//! module that opens the real system does not exist there. In a release build the same lines
//! must compile. (`build.rs` says which of the two this is.)
#![cfg_attr(not(spidercleaner_release_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_release_docs, doc = "```")]
//! // A debug build cannot name the module that opens the real system.
//! #[allow(unused_imports)]
//! use spidercleaner_lib::system_mode;
//! ```
//!
//! This one compiles in every build. It shows that the failure above comes from the missing
//! module and not from a mistake in the test itself.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_lib::sample;
//! ```

pub mod about;
pub mod commands;
pub mod consent;
pub mod core_state;
#[cfg(debug_assertions)]
mod debug_deps;
pub mod dto;
pub mod events;
pub mod icons;
mod menu;
pub mod observer;
pub mod relaunch;
pub mod sample;
pub mod settings;
pub mod sizes;
/// The engine on this computer. Release builds only: a debug build has no such module.
#[cfg(not(debug_assertions))]
pub mod system_mode;
pub mod updater;
pub mod views;

use core_state::{AppCore, CoreParts};
use spidercleaner_core::BuildSafety;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;

/// The name of the engine's folder inside the app's local data folder, on a real system.
pub const SYSTEM_DATA_DIR: &str = "data";

/// The label of the one window. `capabilities/main.json` grants commands to this label.
pub const MAIN_WINDOW: &str = "main";

pub fn run() {
    let context: tauri::Context = context();

    // A debug build with the released app's identifier would use the installed app's data
    // folder and instance lock. It stops here, before Tauri or any plugin starts: plugins are
    // set up before the setup hook, and the single-instance plugin already takes the lock there.
    let safety = BuildSafety::current(&context.config().identifier);
    if safety.must_not_start() {
        eprintln!(
            "this is a debug build with the identifier \"{}\". Development builds must use an \
             identifier ending in .dev: start it with \"npm run tauri:dev\".",
            safety.identifier()
        );
        std::process::exit(2);
    }

    // First, so a second start only raises the window of the first. The lock is keyed on the
    // identifier: a development run (its own identifier) and the installed app do not share it.
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            raise(app);
        }));
    configure(builder)
        .build(context)
        .expect("error while building SpiderCleaner")
        .run(on_run_event);
}

/// The app does not exit while a job runs or a confirmation is open.
///
/// This covers what asks the app first: the app's own Quit item and the close of the last
/// window. On macOS a quit from the Dock, a logout and a shutdown end the app without asking
/// it (the window library has no handler for that question), so they are not refused. The
/// engine then puts unfinished work right at the next start.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    if let tauri::RunEvent::ExitRequested { api, .. } = event
        && must_stay_open(app)
    {
        api.prevent_exit();
        tell_job_still_running(app);
    }
}

/// The window does not close while a job runs or a confirmation is open.
fn on_window_event<R: tauri::Runtime>(window: &tauri::Window<R>, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event
        && window.label() == MAIN_WINDOW
        && must_stay_open(window.app_handle())
    {
        api.prevent_close();
        tell_job_still_running(window.app_handle());
    }
}

/// Says why the window or the app stays open. Does not wait for an answer.
fn tell_job_still_running<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(core) = app.try_state::<Arc<AppCore>>() {
        core.tell_job_still_running();
    }
}

/// True while a job runs or a confirmation is open.
fn must_stay_open<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    app.try_state::<Arc<AppCore>>()
        .is_some_and(|core| core.must_stay_open())
}

/// Everything the app adds to Tauri except the single-instance lock, which belongs to a real
/// start only. The tests build the same app on Tauri's mock runtime.
fn configure<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    wire(builder).setup(|app| {
        // Not in the tests: a Mac menu can be made on the main thread only.
        #[cfg(target_os = "macos")]
        app.set_menu(menu::build(app.handle())?)?;
        install_state(app.handle())?;
        open_main_window(app)
    })
}

/// The plugin, the commands and the handlers, without the setup hook. A test that runs the
/// event loop puts its own state in place and uses this.
fn wire<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        // Registered in every build. Whether it is ever asked is decided in `updater.rs`.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::app_state,
            commands::refresh_state,
            commands::list_apps,
            commands::list_removals,
            commands::list_recovery,
            commands::list_history,
            commands::app_detail,
            commands::app_icon,
            commands::app_size,
            commands::app_data,
            commands::plan_uninstall,
            commands::scan_leftovers,
            commands::plan_cleanup,
            commands::plan_restore,
            commands::plan_purge,
            commands::plan_purge_changed,
            commands::discard_plan,
            commands::run_plan,
            commands::cancel_job,
            commands::rebuild_journal,
            commands::reset_sample_data,
            commands::sample_play_restart,
            commands::get_settings,
            commands::set_settings,
            commands::about_info,
            commands::about_document,
            commands::open_link,
            commands::open_settings,
            commands::update_state,
            commands::update_check,
            commands::update_download,
            commands::update_restart
        ])
        .on_menu_event(menu::on_event)
        .on_window_event(on_window_event)
}

/// Makes the state of the app: the engine (or the reason there is none), the settings and the
/// updater. The mode is decided here, once, from the identifier of the running build.
fn install_state<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    let safety = BuildSafety::current(&app.config().identifier);
    let data_dir = app.path().app_data_dir()?;
    let config_dir = app.path().app_config_dir()?;
    let window_events: Arc<dyn events::Events> = Arc::new(events::WindowEvents::new(app.clone()));
    let clock: Arc<dyn spidercleaner_core::Clock> = Arc::new(spidercleaner_engine::SystemClock);
    let settings = Arc::new(settings::SettingsStore::open(&config_dir, &data_dir));

    // Where a released build works: the home folder, and the engine's folder in the app's
    // local data folder (on Windows the local one, not the roaming one). Only read when the
    // gate allows real folders.
    let system_dirs = match (app.path().home_dir(), app.path().app_local_data_dir()) {
        (Ok(home), Ok(local)) => Some(core_state::SystemDirs {
            home,
            data: local.join(SYSTEM_DATA_DIR),
        }),
        _ => None,
    };
    let core = AppCore::start(CoreParts {
        safety: safety.clone(),
        app_data_dir: data_dir,
        system_dirs,
        // The only consent the app ever uses: a native dialog.
        consent: Arc::new(consent::NativeConsent::new(app.clone())),
        events: Arc::clone(&window_events),
        clock: Arc::clone(&clock),
    });
    let slot = Arc::clone(&core);
    let updater = updater::Updater::new(updater::UpdaterParts {
        // No check and no install in a debug build or with a development identifier.
        allowed: safety.may_act_on_real_roots(),
        backend: Arc::new(updater::PluginBackend::new(app.clone())),
        settings: Arc::clone(&settings),
        events: window_events,
        clock,
        // The updater takes the job slot for an install, so no job starts while the app is
        // being replaced.
        hold_job_slot: Arc::new(move || {
            slot.hold_for_restart()
                .map(|held| Box::new(held) as updater::HeldJobSlot)
        }),
        spawn: updater::thread_spawn(),
    });
    updater.start_timer();

    app.manage(core);
    app.manage(updater);
    app.manage(settings);
    Ok(())
}

/// Opens the one window.
fn open_main_window<R: tauri::Runtime>(
    app: &tauri::App<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    main_window(app)?.build()?;
    Ok(())
}

/// The one window, ready to be built. The tests give it a data folder of their own first.
fn main_window<R: tauri::Runtime>(
    app: &tauri::App<R>,
) -> Result<tauri::WebviewWindowBuilder<'_, R, tauri::AppHandle<R>>, Box<dyn std::error::Error>> {
    // The window is built here (not by tauri.conf.json) so that it can refuse to load
    // anything but the app's own pages.
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .cloned()
        .ok_or("tauri.conf.json has no window with the label \"main\"")?;
    // The stored appearance, so the frame does not start in another theme than the page.
    let theme = app
        .try_state::<Arc<settings::SettingsStore>>()
        .and_then(|settings| native_theme(settings.get().appearance));
    // Set when the app's page has loaded. From then on a released Windows build loads no page
    // again in this window (`may_navigate_on`).
    let loaded = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&loaded);
    Ok(
        tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
            .theme(theme)
            .on_navigation(move |url| may_navigate(url, loaded.load(Ordering::SeqCst)))
            .on_page_load(move |_window, payload| {
                if payload.event() == tauri::webview::PageLoadEvent::Finished
                    && is_app_origin(payload.url())
                {
                    seen.store(true, Ordering::SeqCst);
                }
            })
            .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny),
    )
}

/// The theme of the window frame for a chosen appearance. `None` follows the system.
fn native_theme(appearance: dto::Appearance) -> Option<tauri::Theme> {
    match appearance {
        dto::Appearance::System => None,
        dto::Appearance::Light => Some(tauri::Theme::Light),
        dto::Appearance::Dark => Some(tauri::Theme::Dark),
    }
}

/// Gives the window frame (title bar, native dialogs) the chosen appearance. The page sets its
/// own colours from the same setting.
pub(crate) fn apply_appearance<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    appearance: dto::Appearance,
) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.set_theme(native_theme(appearance));
    }
}

/// The app's configuration and web UI, built in at compile time. The macro may be used only once
/// in a crate, so the tests take the context from here too.
pub(crate) fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// What the tests build their apps from. A test app never has the released identifier and
/// never keeps anything outside the temp folder of its test.
///
/// Tauri makes a data folder for the web view when a window is built: below the local data
/// folder of the identifier, unless the window names another one. With the released identifier
/// that was the installed app's own folder.
#[cfg(test)]
pub(crate) mod test_app {
    use spidercleaner_core::DEV_IDENTIFIER;
    use std::path::{Path, PathBuf};

    /// The app's configuration with the identifier of a development run.
    pub(crate) fn context<R: tauri::Runtime>() -> tauri::Context<R> {
        let mut context = crate::context();
        context.config_mut().identifier = DEV_IDENTIFIER.into();
        context
    }

    /// Where the web view of a test window keeps its data, below the test's temp folder.
    pub(crate) fn webview_dir(tmp: &Path) -> PathBuf {
        tmp.join("webview")
    }

    /// Opens the main window as the app does, with the web view's data below `tmp`.
    pub(crate) fn open_main_window<R: tauri::Runtime>(app: &tauri::App<R>, tmp: &Path) {
        crate::main_window(app)
            .unwrap()
            .data_directory(webview_dir(tmp))
            .build()
            .unwrap();
    }
}

/// Brings the main window to the front.
fn raise<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Whether the window may go to `url`. `loaded` says that the app's page has finished loading.
fn may_navigate(url: &tauri::Url, loaded: bool) -> bool {
    may_navigate_on(url, cfg!(windows), cfg!(debug_assertions), loaded)
}

/// The window loads the app's page once. A released build on Windows refuses every load after
/// that, the app's own address included: WebView2 can load the page again from its own menu
/// ("Refresh", shown when the page lets the menu through) and with its own keys, and a page
/// that is loaded again while a job runs loses the screen that shows the result. The app
/// itself never loads a second page: its screens are one document.
///
/// Not on macOS and Linux: there the web view may have to load the page again by itself
/// (after its content process ended), and the rule was only seen working on Windows. Not in
/// a development build: the Vite server loads the page again after a change.
fn may_navigate_on(url: &tauri::Url, windows: bool, debug: bool, loaded: bool) -> bool {
    let load_once = windows && !debug;
    is_app_origin_on(url, windows, debug) && !(load_once && loaded)
}

/// Only the app's own pages may load in the window; everything else is refused.
fn is_app_origin(url: &tauri::Url) -> bool {
    is_app_origin_on(url, cfg!(windows), cfg!(debug_assertions))
}

/// The app's pages have one address per system: `http://tauri.localhost` on Windows (WebView2
/// has no custom scheme for them) and `tauri://localhost` everywhere else. Each system allows
/// only its own. Outside Windows `tauri.localhost` is just a name for this computer, so
/// allowing it there would let the window load whatever program listens on port 80 or 443.
fn is_app_origin_on(url: &tauri::Url, windows: bool, debug: bool) -> bool {
    // The address must be the plain one: no other port, no user name in it.
    let plain = url.port().is_none() && url.username().is_empty() && url.password().is_none();
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => !windows && plain,
        ("http" | "https", Some("tauri.localhost")) => windows && plain,
        // The Vite dev server, development builds only.
        ("http", Some("localhost")) => debug && url.port() == Some(1420),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use spidercleaner_core::{DEV_IDENTIFIER, RELEASE_IDENTIFIER};

    fn config() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    fn dev_config() -> Value {
        serde_json::from_str(include_str!("../tauri.dev.conf.json")).unwrap()
    }

    #[test]
    fn the_window_may_call_only_the_apps_own_commands_and_listen() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(capabilities["windows"], json!([MAIN_WINDOW]));
        // One permission per command of the contract, in its order, then the two that let the
        // window hear the events Rust sends. No plugin permission, and the window sends no event.
        let mut expected: Vec<String> = dto::COMMANDS
            .iter()
            .map(|command| format!("allow-{}", command.replace('_', "-")))
            .collect();
        expected.push("core:event:allow-listen".into());
        expected.push("core:event:allow-unlisten".into());
        assert_eq!(capabilities["permissions"], json!(expected));
    }

    #[test]
    fn the_web_ui_uses_no_plugin_package() {
        // Updates run on the Rust side, so the window needs no plugin and gets no plugin permission.
        let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        let plugins: Vec<&String> = ["dependencies", "devDependencies"]
            .iter()
            .flat_map(|list| package[list].as_object().unwrap().keys())
            .filter(|name| name.starts_with("@tauri-apps/plugin-"))
            .collect();
        assert!(plugins.is_empty(), "{plugins:?}");
    }

    #[test]
    fn the_identifiers_are_the_ones_the_safety_gate_knows() {
        assert_eq!(config()["identifier"], RELEASE_IDENTIFIER);
        assert_eq!(dev_config()["identifier"], DEV_IDENTIFIER);
    }

    #[test]
    fn the_dev_config_changes_only_names() {
        // Same window, same security settings: the development config must not loosen anything.
        let dev = dev_config();
        let mut keys: Vec<&String> = dev.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["app", "identifier", "productName"]);
        assert_eq!(dev["app"].as_object().unwrap().len(), 1);
        let mut window = dev["app"]["windows"][0].clone();
        let mut released = config()["app"]["windows"][0].clone();
        window.as_object_mut().unwrap().remove("title");
        released.as_object_mut().unwrap().remove("title");
        assert_eq!(window, released);
    }

    #[test]
    fn the_window_has_the_agreed_size() {
        let windows = &config()["app"]["windows"];
        assert_eq!(windows.as_array().unwrap().len(), 1);
        let w = &windows[0];
        assert_eq!(w["label"], MAIN_WINDOW);
        assert_eq!(
            (&w["width"], &w["height"], &w["minWidth"], &w["minHeight"]),
            (&json!(1120), &json!(760), &json!(880), &json!(600))
        );
    }

    #[test]
    fn the_content_security_policy_is_strict() {
        let csp = config()["app"]["security"]["csp"]
            .as_str()
            .unwrap()
            .to_owned();
        let directive = |name: &str| -> Vec<&str> {
            csp.split(';')
                .map(str::trim)
                .find_map(|d| d.strip_prefix(name)?.strip_prefix(' '))
                .unwrap_or_else(|| panic!("no {name} in the policy"))
                .split(' ')
                .collect()
        };
        assert_eq!(directive("default-src"), ["'self'"]);
        assert_eq!(directive("script-src"), ["'self'"]);
        assert_eq!(directive("style-src"), ["'self'"]);
        assert_eq!(directive("object-src"), ["'none'"]);
        assert_eq!(directive("base-uri"), ["'none'"]);
        assert_eq!(directive("form-action"), ["'none'"]);
        // Only Tauri's own IPC: the web UI cannot reach the network.
        assert_eq!(directive("connect-src"), ["ipc:", "http://ipc.localhost"]);
        for loose in ["unsafe-inline", "unsafe-eval", "*", "https:", "data:"] {
            assert!(!csp.contains(loose), "{loose}");
        }
        // Pictures: the app's own files, and the icons of applications, which the page holds
        // as `blob:` addresses it made from the bytes of `app_icon`. The same in a
        // development run. No picture from the network, and none written into the page.
        assert_eq!(directive("img-src"), ["'self'", "blob:"]);
        let dev = config()["app"]["security"]["devCsp"]
            .as_str()
            .unwrap()
            .to_owned();
        let pictures: Vec<&str> = dev
            .split(';')
            .map(str::trim)
            .filter(|d| d.starts_with("img-src"))
            .collect();
        assert_eq!(pictures, ["img-src 'self' blob:"]);
        for policy in [&csp, &dev] {
            assert_eq!(policy.matches("blob:").count(), 1);
            for loose in ["data:", "https:", "http://*", "filesystem:"] {
                assert!(!policy.contains(loose), "{loose}");
            }
        }
    }

    #[test]
    fn the_bundle_and_updater_settings_are_the_decided_ones() {
        let config = config();
        assert_eq!(config["productName"], about::APP_NAME);
        // No "version" here: it comes from Cargo.toml, so there is one place to change.
        assert!(config.get("version").is_none());
        assert_eq!(
            config["bundle"]["targets"],
            json!(["nsis", "appimage", "deb", "app", "dmg"])
        );
        assert_eq!(
            config["bundle"]["windows"]["nsis"]["installMode"],
            "currentUser"
        );
        assert_eq!(config["bundle"]["macOS"]["minimumSystemVersion"], "15.0");
        let updater = &config["plugins"]["updater"];
        assert_eq!(
            updater["endpoints"],
            json!([
                "https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest/download/latest.json"
            ])
        );
        assert_eq!(updater["requireSignedVersion"], true);
        // The project's public update key. Installed apps trust only this one: never replace it.
        assert_eq!(
            updater["pubkey"],
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDREQzAzNUE3ODNDRTEyOEYKUldTUEVzNkRwelhBVFcvcWM3bU1jLzl2SFJqclhxTVhBRkdPbHEwVkh3b3VFdWdWZ0dkTFk5bzYK" // gitleaks:allow (the public key)
        );
    }

    #[test]
    fn package_json_has_the_version_of_the_workspace() {
        // The app reads its version from Cargo.toml. package.json repeats it and must not differ.
        let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        assert_eq!(package["version"], env!("CARGO_PKG_VERSION"));
    }

    /// The app as `run` builds it, on Tauri's mock runtime: the updater plugin reads its settings
    /// from tauri.conf.json, and the window opens as the setup hook opens it. The single-instance
    /// lock and the Mac menu are not part of this: they are seen only in a real start.
    #[test]
    fn the_app_builds_and_opens_its_one_window() {
        let tmp = tempfile::tempdir().unwrap();
        let app = configure(tauri::test::mock_builder())
            .build(test_app::context())
            .unwrap();
        assert!(app.get_webview_window(MAIN_WINDOW).is_none());
        // No state before the setup hook: nothing keeps the app open.
        assert!(!must_stay_open(app.handle()));
        test_app::open_main_window(&app, tmp.path());
        assert!(app.get_webview_window(MAIN_WINDOW).is_some());
        assert_eq!(app.webview_windows().len(), 1);
    }

    /// A test app is a development run: its own identifier, and the data folder Tauri makes
    /// for the web view lies in the temp folder of the test. Before this, every test that
    /// opened a window made the released app's own folder (`%LOCALAPPDATA%` on Windows,
    /// `~/.local/share` on Linux).
    #[test]
    fn a_test_app_has_the_development_identifier_and_its_web_view_folder_in_the_temp_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let app = wire(tauri::test::mock_builder())
            .build(test_app::context())
            .unwrap();
        assert_eq!(app.config().identifier, DEV_IDENTIFIER);
        assert!(!test_app::webview_dir(tmp.path()).exists());
        test_app::open_main_window(&app, tmp.path());
        // Tauri made the folder it was given, so it did not fall back to the identifier's.
        assert!(test_app::webview_dir(tmp.path()).is_dir());
    }

    /// No test takes the context with the released identifier, and no test builds a window
    /// without naming its data folder. Read from the sources, so a new test cannot forget it.
    #[test]
    fn no_test_builds_an_app_or_a_window_the_way_the_released_app_does() {
        fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let name = path.to_string_lossy().replace('\\', "/");
                    out.push((name, std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        assert!(files.len() > 10);
        // The words are put together here so that this test does not find itself.
        let released_context = ["crate::", "context()"].concat();
        let own_context = [" = ", "context();"].concat();
        let window_new = ["WebviewWindowBuilder", "::new("].concat();
        let open = ["open_main_", "window("].concat();
        for (name, text) in &files {
            let lib = name.ends_with("src/lib.rs");
            // The app's context: taken only by `test_app::context` in lib.rs, which changes
            // the identifier.
            let expected = usize::from(lib);
            assert_eq!(text.matches(&released_context).count(), expected, "{name}");
            // The context as it is: only `run`, the start of the real app.
            assert_eq!(text.matches(&own_context).count(), expected, "{name}");
            // A window that a test builds by hand names its data folder on the next lines.
            for (at, _) in text.match_indices(&window_new) {
                let after = &text[at..text.len().min(at + 300)];
                assert!(after.contains(".data_directory("), "{name}: {after}");
            }
            // The app's own way to open the window is called only by the setup hook. Tests
            // use `test_app::open_main_window`.
            let plain = text
                .match_indices(&open)
                .filter(|(at, _)| {
                    let before = &text[..*at];
                    !before.ends_with("test_app::") && !before.ends_with("fn ")
                })
                .count();
            assert_eq!(plain, expected, "{name}");
        }
    }

    #[test]
    fn the_window_frame_follows_the_chosen_appearance() {
        assert_eq!(native_theme(dto::Appearance::System), None);
        assert_eq!(
            native_theme(dto::Appearance::Light),
            Some(tauri::Theme::Light)
        );
        assert_eq!(
            native_theme(dto::Appearance::Dark),
            Some(tauri::Theme::Dark)
        );
    }

    #[test]
    fn only_the_apps_own_pages_may_load() {
        let on = |windows: bool, debug: bool| {
            move |url: &str| is_app_origin_on(&tauri::Url::parse(url).unwrap(), windows, debug)
        };
        // macOS and Linux: the custom scheme, and not the name that is only this computer.
        let unix = on(false, false);
        assert!(unix("tauri://localhost/index.html"));
        assert!(unix("tauri://localhost"));
        assert!(!unix("http://tauri.localhost/"));
        assert!(!unix("https://tauri.localhost/index.html"));
        // Windows: the other way round.
        let windows = on(true, false);
        assert!(windows("http://tauri.localhost/"));
        assert!(windows("https://tauri.localhost/index.html"));
        assert!(!windows("tauri://localhost/index.html"));
        assert!(!windows("http://tauri.localhost:8080/"));
        assert!(!windows("http://user@tauri.localhost/"));
        // The Vite server only in a development build, on its own port.
        for system in [false, true] {
            assert!(on(system, true)("http://localhost:1420/"));
            assert!(!on(system, false)("http://localhost:1420/"));
            for allowed in [on(system, false), on(system, true)] {
                assert!(!allowed("http://localhost:8080/"));
                assert!(!allowed("http://localhost/"));
                assert!(!allowed("https://example.com/"));
                assert!(!allowed("https://tauri.localhost.example.com/"));
                assert!(!allowed("file:///etc/passwd"));
            }
        }
        // The running build uses the rule of its own system.
        let here = |url: &str| is_app_origin(&tauri::Url::parse(url).unwrap());
        assert_eq!(here("tauri://localhost/index.html"), !cfg!(windows));
        assert_eq!(here("http://tauri.localhost/"), cfg!(windows));
        assert_eq!(here("http://localhost:1420/"), cfg!(debug_assertions));
    }

    #[test]
    fn a_released_windows_build_loads_its_page_once() {
        let go = |url: &str, windows: bool, debug: bool, loaded: bool| {
            may_navigate_on(&tauri::Url::parse(url).unwrap(), windows, debug, loaded)
        };
        // The first load is allowed, a second one (the web view's "Refresh") is refused.
        assert!(go("http://tauri.localhost/", true, false, false));
        assert!(!go("http://tauri.localhost/", true, false, true));
        assert!(!go("http://tauri.localhost/index.html", true, false, true));
        // A development build keeps loading: the Vite server does that after every change.
        assert!(go("http://localhost:1420/", true, true, true));
        assert!(go("http://tauri.localhost/", true, true, true));
        // macOS and Linux keep the rule they had.
        assert!(go("tauri://localhost/", false, false, false));
        assert!(go("tauri://localhost/", false, false, true));
        // A foreign page is refused before and after, on every system.
        for windows in [false, true] {
            for debug in [false, true] {
                for loaded in [false, true] {
                    assert!(!go("https://example.com/", windows, debug, loaded));
                    assert!(!go("file:///etc/passwd", windows, debug, loaded));
                }
            }
        }
        // The running build uses the rule of its own system and kind.
        let here = |url: &str, loaded: bool| may_navigate(&tauri::Url::parse(url).unwrap(), loaded);
        assert_eq!(here("http://tauri.localhost/", false), cfg!(windows));
        assert_eq!(
            here("http://tauri.localhost/", true),
            cfg!(windows) && cfg!(debug_assertions)
        );
        assert_eq!(here("tauri://localhost/", true), !cfg!(windows));
    }
}
