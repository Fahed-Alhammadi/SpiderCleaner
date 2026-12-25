//! The real list of running applications: a dummy application is built, started, refused for
//! uninstalling because it runs, and ended again by its process number.
//!
//! A file of its own, so that it is a program of its own: without a run loop the system's list
//! of running applications is the one of the program's first question, and that question must
//! come after the dummy was started.
//!
//! The same rules as `real_macos.rs`: a release test build for macOS only, and only on a
//! GitHub-hosted runner with `SPIDERCLEANER_REAL_TESTS=throwaway-machine`.

#![cfg(all(not(debug_assertions), target_os = "macos"))]

mod support;

use spidercleaner_core::{BlockReason, CancelToken, Scope};
use spidercleaner_platform::{PlatformError, ReadOnlyReason, UninstallOptions};
use std::process::Command;
use support::*;

#[test]
fn a_running_application_is_refused_and_not_closed() {
    if !allowed("the refusal of a running application") {
        return;
    }
    let name = "Example Runner.app";
    let id = format!("{ID_PREFIX}runner");
    let scratch = home_dir().join("spidercleaner-real-test-runner");
    std::fs::create_dir_all(&scratch).unwrap();
    let Some(program) = build_dummy_program(&scratch) else {
        std::fs::remove_dir_all(&scratch).expect("the test removes its own folder");
        println!("NOT CHECKED: this runner has no compiler for the dummy application");
        return;
    };
    let bundle =
        make_runnable_bundle(&home_dir().join("Applications"), name, &id, &program).unwrap();
    let pid_file = scratch.join("pid");

    // Started the way a person starts it. Before the first question to the system.
    let opened = Command::new("/usr/bin/open")
        .args(["-n", "-g"])
        .arg(&bundle)
        .arg("--args")
        .arg(&pid_file)
        .status()
        .expect("open starts");
    assert!(opened.success(), "the dummy application was not started");
    let mut pid = None;
    for _ in 0..120 {
        if let Ok(text) = std::fs::read_to_string(&pid_file)
            && let Ok(number) = text.trim().parse::<u32>()
        {
            pid = Some(number);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let pid = pid.expect("the dummy application wrote its process number");
    // A moment for the system to put it on its list.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let alive = || {
        Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|status| status.success())
    };

    let permit = permit();
    let adapter = adapter(&permit);
    let key = key(Scope::CurrentUser, &id);
    let detail = adapter.detail(&key);
    let preflight = adapter.preflight(&key);
    let prepared = adapter.prepare_uninstall(&key, &UninstallOptions::default());
    let outcome = preflight
        .clone()
        .and_then(|p| adapter.native_uninstall(&permit, &p.app, &CancelToken::new()));
    let still_running = alive();
    let still_there = bundle.join("Contents/Info.plist").is_file();

    // End it by its own process number, then clean up, then judge.
    let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
    for _ in 0..40 {
        if !alive() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    std::fs::remove_dir_all(&bundle).expect("the test removes its own dummy");
    std::fs::remove_dir_all(&scratch).expect("the test removes its own folder");

    println!("detail: {detail:?}\npreflight: {preflight:?}\nuninstall: {outcome:?}");
    assert_eq!(detail.unwrap().read_only, [ReadOnlyReason::Running]);
    assert_eq!(preflight.unwrap().blockers, [BlockReason::Running]);
    assert_eq!(prepared, Err(PlatformError::Blocked(BlockReason::Running)));
    assert_eq!(outcome, Err(PlatformError::Blocked(BlockReason::Running)));
    assert!(still_there, "a running application was moved");
    assert!(still_running, "the application was closed");
}
