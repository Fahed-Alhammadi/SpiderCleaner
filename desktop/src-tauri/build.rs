/// The app's own commands. Naming them here makes Tauri create one permission for each
/// (`allow-app-info`, ...), so a window can call a command only when its capability file
/// grants it. Without this list every window could call every command.
///
/// The list is the one in `../contract/commands.json` and `src/dto.rs` (`COMMANDS`), in the same
/// order. A test compares them. A build script cannot read the crate it builds.
const COMMANDS: &[&str] = &[
    "app_state",
    "refresh_state",
    "list_apps",
    "list_removals",
    "list_recovery",
    "list_history",
    "app_detail",
    "app_icon",
    "app_size",
    "app_data",
    "plan_uninstall",
    "scan_leftovers",
    "plan_cleanup",
    "plan_restore",
    "plan_purge",
    "plan_purge_changed",
    "discard_plan",
    "run_plan",
    "cancel_job",
    "rebuild_journal",
    "reset_sample_data",
    "sample_play_restart",
    "get_settings",
    "set_settings",
    "about_info",
    "about_document",
    "open_link",
    "open_settings",
    "update_state",
    "update_check",
    "update_download",
    "update_restart",
];

fn main() {
    // Tells the documentation test of `src/lib.rs` which kind of build it belongs to: `rustdoc`
    // reads the documentation with debug assertions on, also under `cargo test --release`. The
    // safety gate itself does not depend on this line.
    println!("cargo::rustc-check-cfg=cfg(spidercleaner_release_docs)");
    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none() {
        println!("cargo::rustc-cfg=spidercleaner_release_docs");
    }
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
