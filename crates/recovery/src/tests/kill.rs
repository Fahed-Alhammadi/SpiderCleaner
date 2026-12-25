//! The same crashes with a process that is really killed: the test binary starts itself, the
//! child stops with `abort` at a named failpoint, and the parent reconciles what it left.

use super::crash::{check_after_crash, run_to, script_for};
use super::*;
use std::process::{Command, Stdio};

const ENV_DIR: &str = "SPIDERCLEANER_RECOVERY_KILL_DIR";
const ENV_POINT: &str = "SPIDERCLEANER_RECOVERY_KILL_POINT";

/// The child. Without the variables (a normal test run) it does nothing.
#[test]
fn child_that_is_killed_at_a_failpoint() {
    let (Some(dir), Ok(point)) = (std::env::var_os(ENV_DIR), std::env::var(ENV_POINT)) else {
        return;
    };
    let point = FailPoint::parse(&point).unwrap();
    let dir = PathBuf::from(dir);
    let root = Arc::new(FsRoot::open_sandbox(&dir).unwrap());
    let permit = permit();
    let script = script_for(point, &dir.join(DIR_OBJ), true);
    let mut rec = Recovery::open(
        root.clone(),
        &permit,
        &rel(REC),
        Arc::new(TestClock(AtomicU64::new(1_000))),
        Arc::new(script),
    )
    .unwrap();
    let req = QuarantineRequest {
        item: item(1),
        job: job(7),
        plan: PlanId::from_u128(9),
        plan_digest: "ab".repeat(32).parse().unwrap(),
        app: app(),
        path: rel(DIR_OBJ),
        category: Category::Cache,
        class: Classification::VerifiedTransient,
        expect: root
            .fingerprint(&rel(DIR_OBJ), TreeLimits::default())
            .unwrap(),
    };
    let outcome = run_to(&mut rec, &permit, point, &req);
    // Only reached when the failpoint was not passed.
    eprintln!("the child was not killed at {point:?}: {outcome:?}");
    std::process::exit(3);
}

#[test]
fn a_process_killed_at_every_point_is_reconciled() {
    let child_test = format!(
        "{}::child_that_is_killed_at_a_failpoint",
        module_path!().split_once("::").unwrap().1
    );
    for point in FailPoint::ALL {
        let sb = sandbox();
        sb.tree(DIR_OBJ);
        let before = sb.fp(DIR_OBJ);
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                child_test.as_str(),
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ENV_DIR, sb.dir())
            .env(ENV_POINT, point.as_str())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        #[cfg(any(target_os = "macos", windows))]
        assert_eq!(status.code(), Some(KILLED_EXIT_CODE), "{point:?}");
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            use std::os::unix::process::ExitStatusExt;
            // Killed by SIGABRT, not ended by itself.
            assert_eq!(status.code(), None, "{point:?}: the child ended by itself");
            assert_eq!(status.signal(), Some(6), "{point:?}");
        }
        check_after_crash(&sb, point, DIR_OBJ, &before);
    }
}
