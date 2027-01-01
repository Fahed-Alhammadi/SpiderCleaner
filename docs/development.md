# Building and testing

> **Status:** the app is released (0.2.x). A development build runs the whole flow on sample data: made-up
> applications in a test folder. The adapters for macOS, Linux and Windows are used only by a release build
> under the released identifier. Never build and run such a build on a computer you use while you work on the
> code: read "Tests on a real system" below. CI runs every job named here on each push that changes code.

## What you need

- **Node.js 26** (the current LTS line; CI uses it) with npm.
- **Rust** through [rustup](https://rustup.rs). The exact version is named in `rust-toolchain.toml`. Run
  `rustup toolchain install` in the project folder to get it.
- What Tauri needs on your system, see Tauri's [prerequisites](https://tauri.app/start/prerequisites/):
  - **macOS:** the Xcode Command Line Tools.
  - **Windows:** the Visual Studio C++ build tools and WebView2.
  - **Ubuntu or Debian:**

    ```bash
    sudo apt install build-essential curl wget file libwebkit2gtk-4.1-dev \
      libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
    ```

## Run it

```bash
git clone https://github.com/Fahed-Alhammadi/SpiderCleaner.git
cd SpiderCleaner/desktop
npm ci
npm run tauri:dev
```

`tauri:dev` starts a development build under the identifier `io.spidercleaner.desktop.dev`, with its own data folder.
It cannot act on the apps or folders of your computer. It builds a made-up system with about a dozen sample
applications in the folder `sandbox` below its data folder, and works only there. That is a rule of the project,
not a default you can change: see
[Development builds cannot touch real apps](safety.md#development-builds-cannot-touch-real-apps).

What to try: uninstall "Brightmere Calendar" (it is removed, and has leftovers you can move, restore and delete),
"Quillmoor Writer" (its uninstaller fails), "Havenreef Sync" (says it is done, but stays), "Pixelgrove Paint" (needs
a restart, which Settings can play) and "Lumavane Notes" (its leftovers are protected, because the helper with a
longer identifier is still installed). Settings has "Reset sample data" to start again. The sample system
plays the system the build runs on: on Windows the leftover is the install folder below
`AppData\Local\Programs` of the made-up home folder.

To see the screens of a real system without one, start the web UI alone in a browser: `npm run dev`, then open
`http://localhost:1420/?scenario=system-linux` (also `system-macos` and `system-windows`). A stand-in answers
there. Its applications are made up, and it touches nothing.

A development run leaves these behind. Remove them when you are done:

| System | Folders |
| --- | --- |
| macOS | `~/Library/Application Support/io.spidercleaner.desktop.dev`, and for a run that was not bundled `~/Library/Caches/spidercleaner`, `~/Library/WebKit/spidercleaner` and `~/Library/Preferences/spidercleaner.plist` |
| Linux | `~/.local/share/io.spidercleaner.desktop.dev` and `~/.config/io.spidercleaner.desktop.dev` |
| Windows | `%APPDATA%\io.spidercleaner.desktop.dev` (the sample data, in `sandbox`) and `%LOCALAPPDATA%\io.spidercleaner.desktop.dev` (the data of the web view, in `EBWebView`). No key in the registry. Read on a Windows 11 test machine after one `npm run tauri:dev`, on 2026-12-25. |

The tests leave nothing in these places. A test that opens a window gives it the development identifier and a
data folder in the test's own temporary folder (`desktop/src-tauri/src/lib.rs`, module `test_app`), and a
test reads the sources for that.

## Test it

From the project folder:

```bash
cargo test --workspace
```

All checks that CI runs for a push to `main` and for a pull request (`.github/workflows/ci.yml`), on
Ubuntu, macOS and Windows, when code changed. A push to another branch starts no run: open a pull request,
or start one by hand. A tag starts no CI run of its own: the release workflow asks for a full run that
tested the code the tag points to.

**A push or pull request that changes only texts skips the builds.** The first job of a run (`scripts/ci-changes.mjs`)
compares the commit with the nearest earlier commit that CI tested in full. When only `docs/`, `Website/`,
`screenshots/`, the issue forms, pictures below `assets/` or Markdown files outside `crates/`, `desktop/`,
`scripts/` and `.github/workflows/` differ, the tests on three systems and the tests on real systems are
skipped. The tests of the interface still run then, because some of them read the README and the guides, and
so do the lint and the audit. Everything else is code, also the workflows and `scripts/`.
**The website has a workflow of its own** (`.github/workflows/pages.yml`). A change of `Website/` alone starts
only that one: it runs `desktop/tests/website.test.ts`, measures every page and then publishes. CI leaves these
two checks out, so nothing is tested twice. `npm test` on your computer runs all tests.

**A merge is not tested a second time.** When a pull request passed with every job and is merged, the run on
`main` skips the same jobs, also when texts or pages reached `main` in between. It tests again when other code
reached `main` since the pull request branched off, even if that was taken back, and when the script cannot get
the commit of the pull request. Merge or squash: a pull request with several commits of code that is merged with
"Rebase" is tested again.

**A pull request needs one check, the status `CI passed`.** `.github/workflows/ci-passed.yml` writes it: green when
every workflow the pull request started has ended well, red when one failed or was cancelled. It tests nothing
itself. `main` asks for it, so auto-merge waits for the tests, and GitHub refuses a push to `main` that did not
come through a pull request. That holds for the owner too. A pull request must be against `main` to get it.
When it is red because a runner was missing, start the failed job again: the status follows.

`CHANGELOG.md` and `LICENSE` count as code: the app is built with both inside. When the script cannot tell,
it runs everything. "Run workflow" on the page of the CI workflow (or `gh workflow run ci.yml --ref <branch>`)
always runs everything. To try the rule on a list of paths:
`printf 'README.md\nWebsite/index.html\n' | node scripts/ci-changes.mjs --paths`.

**When one system fails, only that system runs again.** macOS, Windows and Linux are jobs of their own, none
waits for another, and a failure in one does not stop the others. When GitHub had no free runner or the network
failed, start only the failed jobs again: `gh run rerun <run id> --failed` ("Re-run failed jobs"). Never use
"Re-run all jobs", and never push again only to get a new run. What passed stays passed, and the release workflow
accepts such a run once every job in it is green. Do this for the newest run of a branch only: starting an older
one again cancels the newest. When the code is at fault, fix it: the push with the fix starts what it needs.

```bash
cd desktop
npm ci
npm run typecheck        # TypeScript types
npm test                 # interface unit tests
npm run build            # the interface build
cd ..
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --release --locked -p spidercleaner-core -p spidercleaner-fsops -p spidercleaner-platform \
  -p spidercleaner-engine -p spidercleaner-adapter-macos -p spidercleaner-adapter-linux \
  -p spidercleaner-adapter-windows -p spidercleaner-winsys -p spidercleaner
```

The last command runs the crates that have code only a release build contains, as a release build. Some rules
are different there (a release build with the released identifier passes the safety gate), and only this run
sees them. It changes nothing on the computer: these tests use temporary folders and a consent that answers by
itself, and every test that would touch the real system prints "NOT RUN" and returns.

A release build of the Tauri crate embeds `desktop/dist`, so `npm run build` comes first. Debug builds and their
tests do not need it. The app itself is built with the Tauri CLI (`npx tauri build`), which embeds the web UI. A
plain `cargo build --release` leaves it out, and the window of such a build stays empty.

The engine tests write and sync many small files. On a slow disk they take a minute or two. They are much faster
with the temporary folder in memory, on Linux `TMPDIR=/dev/shm cargo test -p spidercleaner-engine`. (The
documentation tests need the default `TMPDIR`: `/dev/shm` does not allow running programs.)

**The tests of the interface on a slow machine.** A wait in these tests (`findBy...`, `waitFor`) gives up
after one second. That limit is not part of what a test asserts, and it must not decide a result. So every
wait first hands the answers that have already arrived to React and lets it draw them, and looks at the
page then (`desktop/tests/settle.ts`, which the test runner loads before every test file). No limit was
raised, and no test is tried twice. Why: on 2026-12-25 a hosted macOS runner on Intel failed one of these
tests, with the list still showing "Loading" after that second. What was measured on the Linux test
machine on 2026-12-26, before and after the change (271 tests each run):

| Run | Before | After |
| --- | --- | --- |
| 30 times in a row, 8 cores | 30 passed | 30 passed |
| 10 times with half a core for the whole run (about 30 seconds a run, as on that runner) | 10 passed | 10 passed |
| With 0.15 of a core (about 110 seconds a run) | 10 of 10 passed | 5 of 5 passed |
| Once with the limit of every wait set to 1 millisecond, as an experiment | 100 tests failed | 1 test failed |

The failure of the runner did not come back in the runs before the change: a steady lack of processor time
is not what that machine had. The last row is the proof instead. With next to no time to wait, 100 tests
depended on the clock before and one does now. That one, "can cancel a running job between two steps" in
`flow.test.tsx`, needs its timers on purpose: it runs on a made-up clock, on which its steps of 40
milliseconds and the limit of one second keep their order however slow the machine is.
A test still ends after 5 seconds in all (the limit of the test runner). The slowest test took 2
seconds on that runner.

A new test file needs nothing for this. A state that only shows while a call is on its way is held by the
test itself, with `pending()` from `helpers.tsx`.

CI also checks the dependencies for known security problems, with `cargo audit` and `npm audit --omit=dev`.
`cargo audit` also finds library versions that their author withdrew ("yanked"). Each is a warning on the page
of the run, which stays green, and the weekly run opens an issue. Move to the next version at once, as a
change of its own.
An advisory that cannot be fixed yet is let pass only on the owner's word, in `.cargo/audit.toml`, with the
reason and the condition for taking it out. `SECURITY.md` names each one.

**After a change of a dependency**, write the third-party notices again and commit the file, or the check
"Third-party notices are up to date" fails. This is needed after a change of a crate the app links, or of an
npm package the shipped interface uses:

```bash
cargo fetch --locked
(cd desktop && npm ci)
node scripts/third-party-notices.mjs    # writes desktop/src-tauri/THIRD-PARTY-NOTICES.txt
```

Dependabot cannot run that script. What to do with one of its pull requests is in
[Releasing](releasing.md#a-pull-request-of-dependabot).

**The window in a small size and at 200 percent** is measured by `desktop/tests/window-measure.mjs`. It is not
part of `npm test`, because it needs a Chromium browser and `playwright-core`. It draws the interface with the
sample backend in four sizes (1120 by 760 and 880 by 600, each at 100 and at 200 percent), walks about 110
states in each, and ends with an error when the page scrolls as a whole, a control cannot be reached or a
text is cut. The three commands are at the top of the file. Run it after a change of a screen or of
`styles.css`. It measures a browser, not the web view of each system. CI runs it in the job `window-layout`,
in the Playwright image that `ci.yml` pins, and the release gate asks for that job.

## Where things are

| Path | What is in it |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | The Rust workspace and the pinned Rust version |
| `crates/core` | `spidercleaner-core`: the rules, in plain Rust with no interface. No Tauri in here. |
| `crates/fsops` | `spidercleaner-fsops`: file operations inside one opened test folder. No link followed, nothing replaced. |
| `crates/recovery` | `spidercleaner-recovery`: the recovery folder. Journal, manifests, quarantine, restore, purge, reconciliation. |
| `crates/storage` | `spidercleaner-storage`: the SQLite index of plans, jobs and recovery items |
| `crates/platform` | `spidercleaner-platform`: the adapter trait and the fixture adapter, a made-up system in a test folder |
| `crates/engine` | `spidercleaner-engine`: the flows, jobs and the lock. The only crate that joins the others. |
| `crates/adapter-macos`, `crates/adapter-linux`, `crates/adapter-windows` | The adapters for real systems. Each has its rules (`adapter.rs` and the files next to it), tested in every build with made-up answers, and its binding to the system (`real.rs`), compiled only into a release build for that system. [architecture.md](architecture.md), section 13. |
| `crates/winsys` | The one crate that may call Windows directly, and the only one with `unsafe`: it starts a program in a Job Object. |
| `scripts/real-linux-app.sh`, `scripts/real-linux-app-gui.sh` | The app against a real Linux, in a throwaway container. See "Tests on a real system". |
| `desktop/` | The interface: React, TypeScript and Vite, with `package-lock.json` |
| `desktop/src-tauri` | The Tauri crate: the window, the commands the interface may call, the native dialogs, settings, updates, the bundle settings |
| `desktop/contract` | The JSON shapes that the window and the Rust side exchange. Both sides are tested against them. |
| `desktop/tests` | The tests of the interface, the tests of the release scripts and of these guides (`public-pages.test.ts`, `website.test.ts`), and `window-measure.mjs` |
| `Website/` | The project website, published with GitHub Pages |
| `docs/` | These guides, and `docs/assets/` with the README pictures |
| `screenshots/` | Screenshots of the app by system, taken from a development run with sample data. `desktop/` is the light set, `desktop/dark/` a dark one. |
| `scripts/readme-pictures.mjs` | Draws `docs/assets/header.png` and makes the feature pictures of the README |
| `scripts/website-pictures.mjs` | Makes the website's icon, link preview and screens in `Website/images/`, and the card for GitHub's social preview in `assets/brand/` |
| `scripts/mock-window.mjs` | Used by both: draws the interface in a browser with the sample backend, at two pixels per point |
| `.github/` | The CI workflows, Dependabot, the issue forms and the pull request template |

## The engine

The engine is the part that will do the work: uninstall with the system's own method, check again, scan for
leftovers, move the chosen ones into the recovery folder, restore, purge. Its design is in
[architecture.md](architecture.md).

**What exists today.** The six crates under `crates/`, and end-to-end tests in `crates/engine/tests/e2e`. Each test
builds a made-up system in a temporary folder (applications, their files, their leftovers), runs the real flows over
it with the real SQLite database and the real recovery folder, and removes the folder again.

**The adapters** are separate crates. A development build runs the engine on the fixture only. The engine opens
with an adapter for a real system only in a release build, with a permit that only the released identifier gets.

A short tour, as a test would write it:

```rust
let fixture = FixtureBuilder::sample(Platform::Macos).build(&empty_temp_dir, &permit)?;
let adapter: Arc<dyn PlatformAdapter> = Arc::new(fixture.adapter()?);
let engine = Engine::open(EngineConfig::new(fixture.data_dir().clone()), adapter, permit, EnginePorts::system())?;

let plan = engine.plan_uninstall(&app)?;                        // preflight, stored, valid for five minutes
let done = engine.run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())?;
let removal = done.removal.expect("verified only when the system says the app is gone");
let scan = engine.scan_leftovers(&removal)?;                    // reads only
let chosen: Vec<_> = scan.candidates.iter().filter(|c| c.preselected()).map(|c| c.id).collect();
let plan = engine.plan_cleanup(scan.id, &chosen)?;             // the engine plans from its own copy of the scan
let summary = engine.apply(plan.body().id, plan.digest(), &CancelToken::new())?;   // moves, never deletes
```

Things to know when you work on it:

- **A debug build is fixture only.** `Engine::open` refuses any other adapter and any root that is not a test
  sandbox. The module for real adapters is not compiled into a debug build at all.
- **One job at a time.** A job holds `engine.lock` in the data folder. A second engine on the same folder gets
  `EngineError::Busy` and can only read.
- **The journal is the truth.** The database is an index. Delete it and the next start builds it again from the
  journal; delete the journal too and the items come back from their manifests. A damaged journal does not stop
  the engine from opening: it reads only, and `Engine::rebuild_journal` sets the damaged file aside and starts a
  new one when a person asks.
- **Nothing from outside is trusted.** `plan_cleanup` takes the ID of a scan the engine made and kept. A purge
  deletes only what its plan describes and the disk still shows.
- **Crashes are tested by playing them.** `EnginePorts` takes two sets of failpoints: the points inside one move
  (`FailPoint`, recovery crate) and the points between the engine's own writes (`EnginePoint`). A failpoint stops
  the engine where it is. The test then opens a new engine and checks that every object is in exactly one place.
  One test kills a child process for real.
- **The sandbox tests run on all three systems.** A few are for Unix only, because they need permission bits or
  a socket file: they have a twin for Windows where the same thing can go wrong there. On Windows the tests
  that make links need the right to make them: an administrator (a hosted runner has it) or Developer Mode.
- **One test needs two volumes.** The cross-volume tests of fsops and recovery run only when
  `SPIDERCLEANER_TEST_SPLIT_ROOT` names a folder that spans volumes, for example in a container started with
  `--tmpfs /split/other --tmpfs /split/priv/items/mnt`. Without it they print that they did not run. CI
  mounts such a folder on Linux and fails when one of the two tests did not run.
  On Windows `scripts/second-volume-windows.ps1` makes the folder with a virtual disk: it attaches a disk
  file, mounts its volume in the two folders, runs the tests of winsys, fsops and recovery that wait for it
  (also `SPIDERCLEANER_TEST_SECOND_VOLUME`, a folder on the new volume, for the rename by handle), then
  detaches the disk and deletes the file. It needs administrator rights and is for a test machine only. It
  is not part of CI.
- **Some tests need a small volume.** The three full-disk tests of the engine run only when
  `SPIDERCLEANER_TEST_SMALL_ROOT` names a folder on a volume of a few megabytes, for example
  `--tmpfs /small:size=6m`. One fills the volume to the last byte and checks that a move loses nothing.
  One checks that the engine still opens, plans and deletes for good on the full volume. One checks that a
  second start leaves the reserve file alone while the lock is held. They take turns. The app has two more:
  a start on a full volume must say that the disk is full, with the sample data, and in a release build
  with the real mode on a made-up home folder (that one also needs the real tests switched on, so it runs
  in a throwaway container only and prints "NOT RUN" in CI).
  CI mounts such a volume on Linux and fails when one of the three engine tests did not run.
- **One test needs a volume behind two devices.** `SPIDERCLEANER_TEST_REMOUNT=<device a>:<device b>:<mount point>`
  (Linux, with the right to mount) lets a test of the recovery crate mount one ext4 image through the first
  device and then through the second, so that the same files come back under another volume number. The
  test mounts and unmounts by itself. Without the variable it prints that it did not run. CI runs it in a
  step of the Linux test job, with two loop devices, and fails when it did not run.
- **The purge of a closed folder needs a normal user.** As root nothing is ever refused, so the test of
  read-only and closed folders proves something only when the tests do not run as root.

## Tests on a real system

The parts that ask a real system are tested with dummy applications that the test installs itself, and only on
machines made for it. Each such test returns at once, printing "NOT RUN", unless
`SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set. **Never set it on a computer you use.** A release build
passes the safety gate, and it would list and could change what is really installed.

| System | Where | How |
| --- | --- | --- |
| Linux | A throwaway container per distribution. Needs Docker. | `crates/adapter-linux/tests/real/run.sh` (the adapter, on Ubuntu 26.04, Ubuntu 24.04 and Debian 13) and `scripts/real-linux-app.sh` (the app layer; with `GUI=1` also the app's window on a virtual display). Nothing is installed on the host. Each container makes two passes. In the first `/usr/bin/pkexec` is a stand-in, which can play another package tool that gets in while the prompt is open. In the second the real `pkexec` and polkitd of the distribution run, with the rule file the package ships: allowed, refused, no prompt to show, a cancelled prompt, and a typed password where polkit's terminal prompt works without systemd (Debian 13, Ubuntu 24.04). The app flow test (`real-linux-app.sh`) uses the stand-in only. The password dialog of a desktop is not proven by either. |
| Windows | A test machine or a hosted runner | `cargo test --release -p spidercleaner-adapter-windows -p spidercleaner-winsys -- --test-threads=1` with the variable set. This also runs the cleanup test: a dummy program is uninstalled, its folder is found, moved into the recovery folder, restored and deleted for good. The dummies are entries that the test writes and removes: for the current user when the test runs without administrator rights, for the machine when it runs with them (an SSH session of an administrator, a hosted runner). SpiderCleaner runs no entry of the current user while it is elevated, and one test checks exactly that. |
| macOS | A GitHub-hosted runner only | The last steps of the macOS entry of the job `test` of `.github/workflows/ci.yml`, named "Real macOS: ...". The tests also ask for `GITHUB_ACTIONS=true`. Not on a Mac anybody uses. |

CI runs all of them on every push to `main` and every pull request that changes code: the jobs `real-linux`, `real-linux-app` and
`real-windows`, and for macOS the steps "Real macOS: ..." of the job `test`. They are steps and not a job
of their own so that a run asks GitHub for one macOS runner: these runners are short at times, and a job
that finds none within 15 minutes is cancelled. The variable is set for the one step that runs the real
tests, and that step fails when a real test prints "NOT RUN". The uninstall of an MSI product is not among them: its test needs a signed-in desktop
(`SPIDERCLEANER_REAL_DESKTOP=signed-in`), because Windows Installer asks its question in a window.

## Rules for code that can remove things

- **Never test against your own apps or folders.** Tests use made-up apps in a temporary folder, or dummy
  applications on a machine that is thrown away afterwards.
- **A new part that asks a real system has two halves.** The rules, over a trait, tested in every build with
  made-up answers. And the binding, behind `#[cfg(not(debug_assertions))]`, with a `compile_fail` test that a
  debug build cannot name it.
- **A debug build must stay harmless.** Do not add a switch that lets it act on the real system, not even for a quick
  test.
- **New logic goes into `crates/core` first**, with tests, before any code for a single system uses it.
- **The interface never names a path or a command.** It sends the ID of something the app already knows.
- **No deleting as a fallback.** If a move to the recovery folder is not possible, the entry is skipped.

## The pictures

The screenshots in `screenshots/desktop/` come from a development run with the sample data, one window at
1120 x 760. The applications in them are made up. Take them again when a screen has changed.

`screenshots/windows/` and `screenshots/linux/` come from a release build on a test machine and in a throwaway
container. They show dummy applications only: the list is narrowed to them with the search field. Both sets
show the whole flow: list, uninstall, leftover, move into the recovery folder, restore. The Windows set also
shows a folder that is skipped because a program in it is running, and a folder that cannot be chosen
because the uninstaller did not lie in it. Pictures 15 to 22 of it are from a later run: a Windows Installer
product of the current user (detail, the native dialog, "Verified removed"), the dialog of "Delete for good"
and its result, a program on a second drive whose folder is only named, and a folder that is not moved
because a drive is mounted in it. The native dialogs in these eight are drawn by the dialog itself, without
the window behind them. In the window a place below the home folder starts with `~`. Only
the confirmation of an uninstall on Windows shows the command line in full, as it will run, and so the
account name of the test machine (`claude`). The Linux set is drawn on a virtual screen with a window manager
and the Ubuntu font: each picture is a capture of that screen, cut to the window with its frame, and a native
dialog is in it as it stood there (`scripts/real-linux-app-gui.sh`).
`screenshots/web/` holds pictures of the website's pages, with their colours reduced to a palette to keep
the files small (`pngquant --quality=95-100`, then `zopflipng`).

Two scripts make the pictures of the README (`docs/assets/`) and of the website (`Website/images/`). The
header and the link preview are drawings. **The three feature pictures and the website's screens are not cut
from the window screenshots.** The Mac the screenshots are taken on has one pixel per point, and a cut from
them is blurry on a modern screen. So a browser draws the app's own interface at two pixels per point, from a
build with the sample backend in the place of the Rust side (`vite build --mode mock`, `desktop/src/mock/`).
The screens, styles and texts are the app's, and the leftovers are those of the sample system: the sample
backend plays `desktop/contract/sample.json`, which a test of the Rust side holds to what a development run
shows. What differs from a window: no title bar, and the letters of the system that runs the browser.
`scripts/mock-window.mjs` says the same.
The last run was in the Playwright container image on Linux, with the Ubuntu font installed.

The scripts need a Chromium browser and `playwright-core`, which the project does not install:

```bash
npm i --prefix /some/scratch/folder playwright-core
(cd desktop && npm ci && npx vite build --mode mock --outDir /some/scratch/mock)
export PLAYWRIGHT_CORE=/some/scratch/folder/ MOCK_DIST=/some/scratch/mock
node scripts/readme-pictures.mjs    # docs/assets/
node scripts/website-pictures.mjs   # Website/images/
```

Both start Google Chrome. With `PLAYWRIGHT_CHANNEL=bundled` they use the browser that Playwright brings itself.
The icon in these pictures is the approved one from `assets/brand/proposed/`. It is only scaled.

`assets/brand/social-preview-1280x640.png` is the card for the repository's social preview on GitHub, which
asks for 1280 x 640 px. It is the page of the link preview drawn on a canvas of that size, in the same
browser, with nothing scaled. `scripts/website-pictures.mjs` writes it together with the link preview.
GitHub has no interface for the upload except the page Settings, Social
preview, so the owner uploads it there.
