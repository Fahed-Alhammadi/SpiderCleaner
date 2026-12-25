//! The limits of [`PluginBackend`], with the real updater plugin and a server on this computer
//! that stops answering. Nothing leaves the computer: the feed is `http://127.0.0.1:<port>`.
//!
//! Without the limits each of these calls waits for ever. A test that hangs proves nothing, so
//! every call runs on its own thread and the test fails when no answer comes in time.

use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// Short limits, so the tests take seconds. The whole download is longer than the silence, so
/// each of the two can be seen to end a download on its own.
const SHORT: Limits = Limits {
    check: Duration::from_secs(2),
    connect: Duration::from_secs(2),
    stall: Duration::from_secs(1),
    download: Duration::from_secs(4),
};
/// How long a test waits for a call that should have ended by its limit.
const PATIENCE: Duration = Duration::from_secs(30);

/// A server that plays a broken feed.
/// - `/silent.json`: takes the request and never answers.
/// - `/stall.json`, `/trickle.json`: a feed that offers version 99.0.0 at `/stall` or `/trickle`.
/// - `/stall`: sends the head and 1000 bytes of 100000, then nothing.
/// - `/trickle`: sends ten bytes every 200 ms, for ever.
struct Feed {
    port: u16,
    done: Arc<AtomicBool>,
}

impl Feed {
    fn start() -> Feed {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || serve(stream, port, &stop));
            }
        });
        Feed { port, done }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for a connection.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn serve(mut stream: TcpStream, port: u16, done: &AtomicBool) {
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while !request.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => request.push(byte[0]),
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split(' ').nth(1).unwrap_or("").to_owned();
    let wait_for_the_end = || {
        while !done.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let feed = |file: &str| {
        // One entry for every system the tests run on.
        let entry = format!(r#"{{"signature":"none","url":"http://127.0.0.1:{port}/{file}"}}"#);
        let platforms: Vec<String> = ["linux", "darwin", "windows"]
            .iter()
            .flat_map(|os| ["x86_64", "aarch64"].map(|arch| format!(r#""{os}-{arch}":{entry}"#)))
            .collect();
        let body = format!(
            r#"{{"version":"99.0.0","platforms":{{{}}}}}"#,
            platforms.join(",")
        );
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: 100000\r\n\r\n";
    match path.as_str() {
        "/silent.json" => wait_for_the_end(),
        "/stall.json" => drop(stream.write_all(feed("stall").as_bytes())),
        "/trickle.json" => drop(stream.write_all(feed("trickle").as_bytes())),
        "/stall" => {
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&[7u8; 1000]);
            let _ = stream.flush();
            wait_for_the_end();
        }
        "/trickle" => {
            let _ = stream.write_all(head.as_bytes());
            while !done.load(Ordering::SeqCst) {
                if stream
                    .write_all(&[7u8; 10])
                    .and_then(|()| stream.flush())
                    .is_err()
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        _ => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
        }
    }
}

/// The plugin as the app registers it, asked through the backend of the app, with the feed of
/// the test in the place of the released one. No window is opened.
fn backend(endpoint: &str, limits: Limits) -> Arc<PluginBackend<tauri::test::MockRuntime>> {
    let mut context = crate::test_app::context();
    let plugin = context
        .config_mut()
        .plugins
        .0
        .get_mut("updater")
        .expect("tauri.conf.json sets the updater");
    plugin["endpoints"] = serde_json::json!([endpoint]);
    // Only in this test: the feed is on this computer, without TLS.
    plugin["dangerousInsecureTransportProtocol"] = serde_json::json!(true);
    let app = crate::wire(tauri::test::mock_builder())
        .build(context)
        .unwrap();
    let backend = Arc::new(PluginBackend::with_limits(app.handle().clone(), limits));
    // The app lives as long as the test process: a call may still be on its way when a test
    // gives up on it.
    std::mem::forget(app);
    backend
}

/// Runs `work` on its own thread. `None` when it has not ended after [`PATIENCE`].
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<(T, Duration)> {
    let (tell, told) = mpsc::channel();
    let started = Instant::now();
    std::thread::spawn(move || {
        let _ = tell.send(work());
    });
    told.recv_timeout(PATIENCE)
        .ok()
        .map(|value| (value, started.elapsed()))
}

#[test]
fn the_app_uses_the_decided_limits() {
    assert_eq!(LIMITS.check, Duration::from_secs(30));
    assert_eq!(LIMITS.connect, Duration::from_secs(30));
    assert_eq!(LIMITS.stall, Duration::from_secs(60));
    assert_eq!(LIMITS.download, Duration::from_secs(2 * 60 * 60));
    let app = crate::wire(tauri::test::mock_builder())
        .build(crate::test_app::context())
        .unwrap();
    assert_eq!(PluginBackend::new(app.handle().clone()).limits(), LIMITS);
}

#[test]
fn a_check_that_gets_no_answer_fails_within_its_limit() {
    let feed = Feed::start();
    let backend = backend(&feed.url("/silent.json"), SHORT);
    let answer = in_time(move || backend.check());
    let (answer, took) = answer.expect("the check never ended: it has no time limit");
    assert_eq!(answer, Err(UpdateFailed));
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < SHORT.check + Duration::from_secs(8), "{took:?}");
}

#[test]
fn a_download_that_stalls_fails_after_the_allowed_silence() {
    let feed = Feed::start();
    let backend = backend(&feed.url("/stall.json"), SHORT);
    assert_eq!(backend.check(), Ok(Some("99.0.0".to_owned())));
    let answer = in_time(move || {
        let mut seen = 0;
        let answer = backend.download(&mut |bytes, total| {
            assert_eq!(total, Some(100_000));
            seen = bytes;
        });
        (answer, seen)
    });
    let ((answer, seen), took) =
        answer.expect("the download never ended: a silent server is not noticed");
    assert_eq!(answer, Err(UpdateFailed));
    // It had begun: the bytes that came were counted.
    assert_eq!(seen, 1000);
    // The silence ended it, well before the limit for the whole download.
    assert!(took >= SHORT.stall, "{took:?}");
    assert!(took < SHORT.download, "{took:?}");
}

#[test]
fn a_download_that_only_trickles_fails_at_the_limit_for_the_whole_download() {
    let feed = Feed::start();
    let backend = backend(&feed.url("/trickle.json"), SHORT);
    assert_eq!(backend.check(), Ok(Some("99.0.0".to_owned())));
    let answer = in_time(move || {
        let mut seen = 0;
        let answer = backend.download(&mut |bytes, _| seen = bytes);
        (answer, seen)
    });
    let ((answer, seen), took) =
        answer.expect("the download never ended: it has no limit for the whole");
    assert_eq!(answer, Err(UpdateFailed));
    assert!(seen > 0 && seen < 100_000, "{seen}");
    // Never silent for a second, so only the limit for the whole download can have ended it.
    assert!(took >= SHORT.download, "{took:?}");
    assert!(took < SHORT.download + Duration::from_secs(8), "{took:?}");
}

/// The state machine with the real plugin behind it: a check that gets no answer ends in
/// `failed`, and from there the person can check again. Before the limits the state stayed
/// `checking`, where no second check starts.
#[test]
fn a_stalled_check_ends_in_failed_and_the_next_check_is_possible() {
    use crate::events::fake::Recorded;
    use crate::settings::SettingsStore;
    let feed = Feed::start();
    let tmp = tempfile::tempdir().unwrap();
    let settings = Arc::new(SettingsStore::open(
        &tmp.path().join("config"),
        &tmp.path().join("data"),
    ));
    let updater = Updater::new(UpdaterParts {
        allowed: true,
        backend: backend(&feed.url("/silent.json"), SHORT),
        settings,
        events: Arc::new(Recorded::default()),
        clock: Arc::new(spidercleaner_engine::SystemClock),
        hold_job_slot: Arc::new(|| None),
        spawn: thread_spawn(),
    });
    let checking = updater.check().unwrap();
    assert_eq!(checking, UpdateStateView::Checking { manual: true });
    // A second check while the first is under way changes nothing.
    assert_eq!(updater.check().unwrap(), checking);
    let started = Instant::now();
    while matches!(updater.state(), UpdateStateView::Checking { .. }) {
        assert!(started.elapsed() < PATIENCE, "the state stayed at checking");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(matches!(
        updater.state(),
        UpdateStateView::Failed {
            step: UpdateStep::Check,
            last_checked_at_ms: Some(_)
        }
    ));
    // From `failed` a check starts again.
    assert_eq!(
        updater.check().unwrap(),
        UpdateStateView::Checking { manual: true }
    );
    // Wait for that check too: its thread writes the state file when it ends, and after the
    // test that made the temp folder again, for good.
    let started = Instant::now();
    while matches!(updater.state(), UpdateStateView::Checking { .. }) {
        assert!(started.elapsed() < PATIENCE, "the state stayed at checking");
        std::thread::sleep(Duration::from_millis(100));
    }
}
