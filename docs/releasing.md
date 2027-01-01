# Releasing SpiderCleaner

> **Status:** version 0.1.0 is the first release, tagged on 2026-12-25. The repository exists since that day,
> `main` is pushed and the website is live. The parts of the release workflow were tried by hand before (see
> "What was tried" at the end). The tag of 0.1.0 was the first time the whole workflow ran with its secrets:
> the run was green on the first attempt, and the release was published at 18:35 UTC ("The first tag,
> 2026-12-25" at the end says what it showed). What ran on the sources is in
> [architecture.md](architecture.md), 13.15 to 13.24. The owner tested the released 0.1.0 by hand on his own
> Mac afterwards: "What was tried" and 13.25. Since 2026-12-26 a push that changes only texts skips the
> builds in CI (13.26). Version 0.2.0 (icons and sizes, 2026-12-26) is the second release and the first one
> an installed app can update to: "After publishing" says what must be watched. Version 0.2.1 (sort, install
> date, one Dock icon after an update on macOS, 2026-12-27) is the third. Version 0.2.2 (the icons of
> real applications on macOS, 2026-12-27) is the fourth. Version 0.2.3 (a security
> fix in two libraries on Linux) is the fifth. Version 0.2.4 (a security fix in a library on Linux) is the sixth.

This page is the checklist for a release. Run it by hand before each tag. It is long on purpose: SpiderCleaner
removes applications, and an update reaches every installed copy.

## How a release works

1. You push a tag `vX.Y.Z` that points at a commit on `main`.
2. `.github/workflows/release.yml` builds the packages, signs them, **installs and opens exactly those files on
   clean computers**, and makes a **draft** release of them. When one system fails, there is no draft.
3. You look at the draft and publish it.
4. From that moment the installed apps find it. They read
   `https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest/download/latest.json`. They never call the
   GitHub API.

A draft is not "latest". Until you publish, no installed app sees the new version.

| File in the release | For |
| --- | --- |
| `SpiderCleaner_X.Y.Z_universal.dmg` | macOS 15 or later, Apple silicon and Intel. Signed with the Developer ID, notarized, stapled. |
| `SpiderCleaner_X.Y.Z_universal.app.tar.gz` | The update for macOS. Not for people to download. |
| `SpiderCleaner_X.Y.Z_x64-setup.exe` | Windows 11, 64-bit. Installs for the current user. Not code signed. |
| `SpiderCleaner_X.Y.Z_amd64.deb` | Ubuntu 24.04 and 26.04, Debian 13. |
| `SpiderCleaner_X.Y.Z_amd64.AppImage` | The same systems, without installing. |
| `latest.json` | The update list with the signatures. Every file name above must stay as it is: installed apps ask for them. |
| `SHA256SUMS.txt` | Checksums of the files above. |

There is no build for Windows on ARM or Linux on ARM, and no MSI.

## Before the first release only

- [x] **macOS, Linux and Windows are finished.** No repository and no release before that (owner's decision).
      All three are written. macOS has the fewest automatic tests on a real system: see "What was tried".
- [x] **The polkit action can be read.** `crates/adapter-linux/polkit/io.spidercleaner.desktop.policy` must be
      well-formed XML. Two hyphens inside its comment once made polkitd drop the file. That is repaired
      (2026-12-25), and a test in `crates/adapter-linux/tests/polkit.rs` reads the file for it. The release job
      (`scripts/release-check-deb.sh`) checks only that the file in the built package is well-formed and
      unchanged. Whether a running polkitd accepts the action is asked by `scripts/release-trial-linux.sh`,
      which is run by hand (part 2 below).
- [x] **Third-party notices.** The app ships MIT and Apache code that asks for its notice.
      `desktop/src-tauri/THIRD-PARTY-NOTICES.txt` lists every crate the app links and every npm package of the
      interface, with the license texts they carry. About shows it as "Third-party licenses". It is written
      by `node scripts/third-party-notices.mjs` (after `cargo fetch --locked` and `npm ci`). CI fails when it
      does not fit the lock files, and the release workflow refuses a tag without it.
- [x] **The links in About.** They were hidden until the repository existed. Switched on 2026-12-25
      (`REPOSITORY_PUBLISHED` in `desktop/src-tauri/src/about.rs`, and the tests next to it): About shows its
      six link rows, and Settings shows "All releases" in a build that cannot update itself. Each address was
      asked once and answered. The release workflow refuses a tag while the switch is off.
- [x] **One update trial per package type, with a throwaway key.** The first release must be able to update
      itself, and nothing in the workflow shows that: it proves that `latest.json` and the signatures are
      right, not that an installed app downloads, checks, installs and restarts. A defect there cannot be
      repaired by an update. So, on the test machines: build 0.1.0 and a 0.1.1 from a scratch copy with
      `tauri build --config` that sets `plugins.updater.pubkey` to a throwaway key and `endpoints` to a feed on
      the test machine, sign both with that key, install 0.1.0 (the `.deb` and the AppImage in a container,
      the installer on the Windows VM) and watch it reach 0.1.1 through "Restart to update". Two scripts do all
      of it: `sh scripts/update-trial-linux.sh OUT` on the Linux VM and
      `pwsh -File scripts\update-trial-windows.ps1 -Source COPY -Out OUT` on the Windows VM (COPY is a scratch
      copy: the script changes its version number). **Done once on 2026-12-25, all three passed** (see "What
      was tried"). Run them again when the updater, the bundle settings or Tauri change before the tag. macOS
      cannot be tried this way before the owner's own test: the release notes of 0.1.0 say so.
- [x] **The changelog entry.** Done 2026-12-25: `CHANGELOG.md` has `## 0.1.0 (2026-12-25)` and a fresh, empty
      `## Unreleased` on top. The app shows the entry of its version as "What's new".
- [x] **Take the pictures again.** Done on 2026-12-25, after the last changes of the interface
      (`docs/architecture.md`, 13.16): `screenshots/desktop` and its dark set from a development window on a
      Mac; `screenshots/windows` from a release build with a dummy program whose uninstaller lies in its own
      folder; `screenshots/linux` with `GUI=1 scripts/real-linux-app.sh`; `docs/assets` and `Website/images`
      with `scripts/readme-pictures.mjs` and `scripts/website-pictures.mjs`, which draw the interface in a
      browser at two pixels per point ([Building and testing](development.md#the-pictures) says how);
      `screenshots/web` with pictures of the website's pages. Taken once more later that day, after the
      changes of `docs/architecture.md` 13.17. Take them again when a screen changes.
- [x] **Linux pictures of the leftovers, the move and the restore.** Done on 2026-12-25:
      `scripts/real-linux-app-gui.sh` drives the dummy Flatpak through the window (uninstall, leftover, move,
      restore) and checks its data folder after each step. `screenshots/linux` shows all of it.
- [x] **One uninstall of an MSI product** on the Windows test VM, with a dummy product made for the test.
      Done on 2026-12-25 (`crates/adapter-windows/tests/real_windows_msi.rs`, `docs/architecture.md` 13.18):
      installed for the current user, shown as "This user" without the hint about administrator rights,
      removed through the adapter, the question of Windows Installer answered by the test. It needs a signed-in desktop, so it is not part of the CI job. Not run: a
      product for all users (the prompt for administrator rights) and a vendor's real MSI. Run it again
      when the Windows adapter or `winsys::start` changes.
- [x] **A second volume, "Delete for good" and an MSI product in the window on Windows.** Done on 2026-12-25
      (`docs/architecture.md` 13.20): `pwsh -File scripts\second-volume-windows.ps1 -Work <new folder>` on
      the Windows VM in an elevated session makes a virtual disk, runs the tests that need it and takes the
      disk away. The window of a release build was driven with dummy programs. Run the script again when
      `crates/fsops/src/windows.rs` or `crates/winsys/src/fs.rs` changes.
- [x] **The pages that say there is no release yet.** Changed on 2026-12-25, in the commit that is tagged. The
      check names every line that still says it, and the release workflow refuses a tag while one is left:

  ```bash
  node scripts/release-version.mjs --tag v0.1.0 --repository Fahed-Alhammadi/SpiderCleaner
  ```

  It reads every `.md` and `.html` file of the repository for the words `nothing is released`,
  `not released`, `no release exists` and `no download`. Words in a code span, like these, do not count.
  Today it names no file. **Changed by hand too, because the check cannot judge them:** the status blocks of
  `CONTRIBUTING.md`, `docs/development.md` and `docs/testing-on-macos.md`, the sentences about the time
  before the first release in `SECURITY.md` and `Website/index.html`, and every place that said the macOS
  part had never run. They now say what the run on the hosted Mac and the owner's test by hand showed, and
  what they did not (see "What was tried"). The README names the download for each system under "Quick start" and says that the Windows
  installer is not code signed, so Windows shows SmartScreen on a first install.
- [x] **The owner's decisions (2026-12-25):** the icon and the palette are approved, the exact-identifier rule
      stays on (`EXACT_ID_CLEANUP_ON_REAL_ROOTS`), and the raw icon master is not published: `.gitignore` keeps
      it out, with the note about it and the unused candidates.
- [ ] **The update key has an offline copy** (password manager). A lost key forces every user to reinstall. The
      key belongs to this project only. Never replace it and never use it elsewhere.
- [ ] **Trademark check of the name** by hand (TMview, WIPO Brand Database, classes 9 and 42).
- [x] **The repository on GitHub and its settings:** the next part, step by step. Done 2026-12-25, except the
      third ruleset (only the owner creates release tags), which is needed from the first collaborator on.
- [x] **The first runs on GitHub:** the part after it. CI green once with every job, then one dry run of the
      release workflow. Done 2026-12-25: CI was green with all 12 jobs for the commit that was tagged, and
      the dry run ended green. Both needed more than one attempt for a job on macOS: GitHub had no free
      runner (see "When something goes wrong").

## The repository on GitHub, once, in this order

The owner creates the repository. Every setting below is a GitHub setting: the owner sets it, or says yes
before somebody else does. No value of a secret is written here or anywhere in the repository. All commands
run on the Mac, in the project folder.

### 1. Create the repository, and do not push yet

- [x] Owner `Fahed-Alhammadi`, name `SpiderCleaner`, **public**, empty (no README, no license and no
      `.gitignore` from GitHub: the sources have them). The default branch is `main`, as it is here.

  ```bash
  gh repo create Fahed-Alhammadi/SpiderCleaner --public --source . --remote origin
  ```

  Exactly this owner and name: the app asks this address for updates, and the release workflow refuses a
  tag in a repository with another one (`node scripts/release-version.mjs --repository OWNER/NAME`).

### 2. GitHub Pages, before the first push

- [x] Settings, Pages, "Build and deployment", **Source "GitHub Actions"**. Or:

  ```bash
  gh api -X POST repos/Fahed-Alhammadi/SpiderCleaner/pages -f build_type=workflow
  ```

  Why now: the workflow `Website` (`.github/workflows/pages.yml`) runs on the first push to `main`, and its
  step `configure-pages` fails with "Get Pages site failed" while Pages is off. If GitHub does not take
  the setting while the repository is empty, or the push came first: set it right after the push, then run
  the workflow again by hand (`gh workflow run pages.yml`). The red first run does no harm.
- [x] GitHub makes the environment `github-pages` by itself. Leave it as it is (deployments from `main`).

### 3. Security settings, before the first push

- [x] Private vulnerability reporting (the link in `SECURITY.md` needs it), Dependabot alerts, Dependabot
      security updates, secret scanning and push protection:

  ```bash
  gh api -X PUT repos/Fahed-Alhammadi/SpiderCleaner/private-vulnerability-reporting
  gh api -X PUT repos/Fahed-Alhammadi/SpiderCleaner/vulnerability-alerts
  gh api -X PUT repos/Fahed-Alhammadi/SpiderCleaner/automated-security-fixes
  gh api -X PATCH repos/Fahed-Alhammadi/SpiderCleaner \
    -f 'security_and_analysis[secret_scanning][status]=enabled' \
    -f 'security_and_analysis[secret_scanning_push_protection][status]=enabled'
  ```

- [x] **Auto-merge stays off until `main` asks for `CI passed`** (part 6): without a required check it merges at
      once. On since 2027-01-01: `gh api repos/Fahed-Alhammadi/SpiderCleaner --jq .allow_auto_merge` prints `true`.
- [x] Wiki off, and the description, the website and the topics of the "About" box. The words are the
      owner's: take the first line of the README as the description.

  ```bash
  gh repo edit Fahed-Alhammadi/SpiderCleaner --enable-wiki=false \
    --homepage https://fahed-alhammadi.github.io/SpiderCleaner/ --description "..." --add-topic ...
  ```

### 4. The environment `desktop-release` and its six secrets, before any tag

If the environment does not exist when a tag is pushed, GitHub makes an empty one without a rule, and the
jobs stop with "secret is not set". So make it first.

- [x] The environment, with the deployment rule "Selected branches and tags" and one rule: **tag `v*`**.
      Settings, Environments, New environment. Or:

  ```bash
  gh api -X PUT repos/Fahed-Alhammadi/SpiderCleaner/environments/desktop-release --input - <<'JSON'
  {"deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}}
  JSON
  gh api -X POST repos/Fahed-Alhammadi/SpiderCleaner/environments/desktop-release/deployment-branch-policies \
    -f name='v*' -f type=tag
  ```

  No required reviewer and no wait timer are set. The first tag showed that the rule lets a `v*` tag
  through (2026-12-25: the jobs `macos-package` and `sign` got the environment). A manual run on `main` asks
  for no environment, so the rule is never asked to keep one out.
- [x] The six secrets, in this environment, each from its file in `Keys/`. No value is typed or printed:

  ```bash
  base64 -i Keys/MACOS_CERTIFICATE_P12.p12 | gh secret set MACOS_CERTIFICATE_P12 --env desktop-release
  gh secret set MACOS_CERTIFICATE_PASSWORD --env desktop-release < Keys/MACOS_CERTIFICATE_PASSWORD.txt
  gh secret set APP_STORE_CONNECT_API_KEY_P8 --env desktop-release < Keys/APP_STORE_CONNECT_API_KEY_P8
  gh secret set APP_STORE_CONNECT_API_KEY_ID --env desktop-release < Keys/APP_STORE_CONNECT_API_KEY_ID.txt
  gh secret set APP_STORE_CONNECT_API_ISSUER_ID --env desktop-release < Keys/APP_STORE_CONNECT_API_ISSUER_ID.txt
  gh secret set UPDATE_SIGNING_KEY --env desktop-release < Keys/UPDATE_SIGNING_KEY.pem
  ```

  **The certificate is the only one that is not the file itself:** the workflow decodes it with
  `base64 --decode`, so the secret must be the base64 text of the `.p12`. Set from the file directly, the
  import of the certificate fails in a tagged run. The other five are the file as it is (`gh` takes
  the line break at the end away). `Keys/APPLE_TEAM_ID.txt` is used by no workflow and needs no secret.
- [x] `gh secret list --env desktop-release` shows the six names. No secret is set for the repository
      itself, only for this environment.

### 5. Push `main`

- [x] When the owner says so: `git push -u origin main`. Then go to "The first runs on GitHub" below.
- [x] Dependabot starts with this push: expect its first pull requests the same day. See "A pull request
      of Dependabot".

### 6. Rulesets, after the push and before the first tag

- [x] **"Protect main":** no deletion and no force push on the default branch.

  ```bash
  gh api -X POST repos/Fahed-Alhammadi/SpiderCleaner/rulesets --input - <<'JSON'
  {"name": "Protect main", "target": "branch", "enforcement": "active",
   "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
   "rules": [{"type": "deletion"}, {"type": "non_fast_forward"}]}
  JSON
  ```

- [x] **"Main asks for CI passed"** (2027-01-01): a pull request is merged only when its status `CI passed` is
      green, and auto-merge waits for it. Nobody can go round it, the owner included (no bypass), so GitHub
      refuses a push to `main`: every change goes through a pull request. Tried once: refused.
      Only GitHub Actions may give the status (integration 15368).

  ```bash
  gh api -X POST repos/Fahed-Alhammadi/SpiderCleaner/rulesets --input - <<'JSON'
  {"name": "Main asks for CI passed", "target": "branch", "enforcement": "active",
   "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
   "rules": [{"type": "required_status_checks", "parameters": {
     "strict_required_status_checks_policy": false,
     "required_status_checks": [{"context": "CI passed", "integration_id": 15368}]}}]}
  JSON
  ```

- [x] **"Release tags are final":** nobody can move or delete a `v*` tag, the owner included (no bypass).

  ```bash
  gh api -X POST repos/Fahed-Alhammadi/SpiderCleaner/rulesets --input - <<'JSON'
  {"name": "Release tags are final", "target": "tag", "enforcement": "active",
   "conditions": {"ref_name": {"include": ["refs/tags/v*"], "exclude": []}},
   "rules": [{"type": "update"}, {"type": "deletion"}]}
  JSON
  ```

- [ ] **"Release tags: only the owner creates them":** a second ruleset, because a bypass counts for a whole
      ruleset. Target tags `v*`, the rule "Restrict creations", bypass list: "Repository admin", always. Set
      it in Settings, Rules, Rulesets, where the bypass list can be picked. While the repository has no
      collaborator, only the owner can push a tag anyway. It is needed from the first collaborator on.
- [ ] So a tag is final: when a tagged build cannot be cured by running the workflow again, the next
      version number is used (see "When something goes wrong"). Check before tagging, not after.

The settings were made on 2026-12-25. Each ticked box above was read back from GitHub that day: the
repository is public, Pages builds from a workflow, the five security settings are on, auto-merge and the
wiki are off, the environment `desktop-release` lets only tags `v*` through and holds the six names, the
repository itself holds no secret, and the two rulesets are active. That each secret holds the right value
was shown by the first tagged run the same day: the import of the certificate, both notarizations and the
signatures for the updater passed. Changed since: auto-merge may be used (2027-01-01), with the ruleset
"Main asks for CI passed".

## The first runs on GitHub

The workflows ran for the first time on 2026-12-25, with the first push. Have CI green for the commit
before the tag, because a tag is final.

- [x] **CI is green once** on `main`, with every job: the tests on three systems, `real-macos`,
      `real-linux` (three images), `real-linux-app`, `real-windows`, `window-layout`, lint and audit.
      Done 2026-12-25: the first run was green on its third attempt (the macOS test job was cancelled twice
      for lack of a runner), and the run for the commit that was tagged (51823374175) was green on the first
      attempt, all 12 jobs. (`real-macos` was a job of its own on that day. Since 2026-12-26 the real
      macOS tests are the last steps of the macOS test job, see below.)
- [x] **Read three steps of the Linux test job:** "The cross-volume tests ran", "The full-disk tests ran"
      and "The remount test (one volume behind two devices)". Each fails when its tests only passed without
      testing. The remount step makes one ext4 image behind two loop devices and hands `mount` and `umount`
      to `sudo` (`SPIDERCLEANER_TEST_REMOUNT`). In the first run (2026-12-25) all three steps passed on the
      hosted runner, loop devices included: two cross-volume tests, four full-disk tests and the remount
      test ran. If a hosted runner refuses loop devices one day, run it by hand on the VM before a release that
      touches `crates/recovery` or `crates/fsops` (the commands are the step's own), and say so here.
- [x] **Read the log of `window-layout`.** It ends with "Nothing found at 100 and at 200 percent." The job
      runs in a container as the runner's user (`--user 1001`). In the first run on GitHub (2026-12-25)
      it ended with that line, and the website with "Nothing found from 320 to 1440 px".
- [x] **Read the log of `real-macos`, line by line.** It was the first time the macOS binding
      (`crates/adapter-macos/src/real.rs`) ran at all. A green mark is not enough. What the run of 2026-12-25
      showed is in "What was tried" below.
- [x] **Read the steps "Real macOS: ..." of the job "Test (macos-26)", line by line, in their first
      run.** Since 2026-12-26 the real macOS tests are the last four steps of the macOS test job and no
      job of their own, so a run asks GitHub for one macOS runner and not for two. Look for three things
      in the step "Real macOS: cargo test (macOS adapter, release build, real tests)": every real test
      ends with `ok`, the dummy applications go to the Trash, and no line says "NOT RUN" (the step fails
      on such a line). Then read "Real macOS: what is left". First run in this form on 2026-12-26
      (commit e911bb1, all jobs passed on the first attempt): the runner was arm64, the three dummy
      applications went to the Trash with their content, the second copy was known and then not known, the
      running dummy was refused, every real test ended with `ok` and none printed "NOT RUN".
- [ ] **Write down how long each job took** from an empty cache, and lower the timeouts in
      `.github/workflows/ci.yml` to about twice that. Measured in the three runs of 2026-12-25 (the first
      from an empty cache, then with the cache): the test job 21 and 11 to 16 minutes on Windows, 14 and 7
      on macOS (Apple silicon), 11 and 4 on Ubuntu; the real tests 1 to 6 minutes; `window-layout` 4. The
      limits were lowered on 2026-12-26: the real tests and `window-layout` 10 minutes, `real-linux-app`
      15, the test job 45 (twice the slowest measured time, Windows from an empty cache). The macOS entry of the test job now also
      runs the real macOS tests: with the cache the whole entry took 8 minutes on 2026-12-26, of which the
      real tests took 52 seconds. **Still open:** its time from an empty cache. The build cache is kept also when a later step fails, and only a run on `main`
      saves one.
- [x] **The Intel macOS runner was tried and dropped** (2026-12-25, run 51849987252). The macOS test job
      ran on `macos-26-intel` for one commit, to ask for fewer Apple silicon runners. The runner came at
      once. `cargo test` then ran for 49 minutes until GitHub ended the job ("The hosted runner lost
      communication with the server", no log kept). On the next try a test of the interface gave up after
      its one second on that machine. The same Rust tests, built for Intel, passed under Rosetta on an
      Apple silicon Mac (804 passed). The job is on `macos-26` again. If a macOS job is cancelled after 15
      minutes in the queue, that is GitHub having no runner: start the failed jobs again ("Re-run failed
      jobs" of the newest run only, never of an older run, which would cancel the newest one).
- [x] **The website:** the run of `Website` is green and `https://fahed-alhammadi.github.io/SpiderCleaner/`
      opens.
- [x] **One dry run of the release workflow** (Actions, Release, "Run workflow" on `main`). It builds
      everything without secrets and keeps the files on the run. Download the artifact `release-signed` and
      look at the seven file names and at `latest.json`. Done 2026-12-25 (run 51816100852): green on the
      third attempt. The job `macos` was cancelled twice for lack of a runner, and "Re-run failed jobs"
      went on with the Windows and Linux packages of the first attempt.

What only these runs could show, and what they showed on 2026-12-25:

| What | Where it showed | Result |
| --- | --- | --- |
| The macOS binding and Launch Services | `real-macos` (since 2026-12-26 the steps "Real macOS: ..." of the macOS test job) | Passed. "What was tried" lists what the log showed. |
| The AppImage built on the `ubuntu-24.04` runner itself (tried only in a container before) | dry run and first tag, `build` | Built both times. |
| The universal Mac build with `--no-sign`, and the plain dmg from `hdiutil` on the runner | dry run and first tag, `macos` and `macos-package` | Built both times. |
| An empty `environment:` on a manual run | dry run, `macos-package` and `sign` | The jobs ran without an environment and without a secret. |
| The import of the `.p12`, `codesign` with the Developer ID, notarization and stapling | first tag, `macos-package` | Passed: "status: Accepted" twice, and `spctl` accepted the app and the dmg. |
| The rule of `desktop-release` for a tag | first tag | The tag `v0.1.0` got the environment in `macos-package` and in `sign`. |
| `gh release view`, `create` and `download` on a draft | first tag, `draft` | Passed: a draft with seven files, checked again after the download. |
| Whether "Re-run failed jobs" hands an earlier attempt's artifacts to the new attempt | dry run, third attempt | Yes: `sign` took the Windows and Linux packages of the first attempt. |
| Whether "Re-run all jobs" works after a job has uploaded its artifact | not tried | Not known. Since 2026-12-26 each upload replaces an artifact of the same name, so an upload should not stop it. Use "Re-run failed jobs" (`gh run rerun <id> --failed`) all the same: it builds nothing twice. |

## A pull request of Dependabot

Dependabot opens pull requests on Mondays: one for the small updates of the crates, one for those of the
npm packages, one for the workflows, one for a new stable Rust (`rust-toolchain.toml`), and one for each new
major version. Nothing is merged by itself. Auto-merge may be switched on for one of them by hand: it waits
for the status `CI passed`.

**A pull request that changes a crate the app links, or a package of the interface, fails CI** in the step
"Third-party notices are up to date" of the Ubuntu test job. The notices file lists each package with its
version, and Dependabot cannot run the script that writes it. The check is not weakened for it: write the
file again on the branch of the pull request. On the Mac, with the number of the pull request:

```bash
gh pr checkout NUMBER
cargo fetch --locked
(cd desktop && npm ci --ignore-scripts)
node scripts/third-party-notices.mjs
git add desktop/src-tauri/THIRD-PARTY-NOTICES.txt
git commit -m "Third-party notices for the updated packages"
git push
git switch main
```

The push starts CI again for the pull request. Read the diff of the notices before the commit: a new license
or a package with no license file shows there. Then merge it, or switch on auto-merge,
which waits for `CI passed`. `desktop/node_modules` is not committed: remove it afterwards if it was not there before.

A pull request that only changes build tools (npm `devDependencies`, crates that only build or test), a
workflow or the Rust version does not touch the notices and needs none of this.

## Before every tag

### 1. The sources

- [ ] `main` is what you want to release, and CI is green for its newest commit **with every job**. The
      release workflow checks this too and stops otherwise.
- [ ] **The release commit** (version, changelog, notices) reaches `main` through a pull request like every
      other change, merged as one commit. No script commits or pushes to `main`. The tag is set on the merged
      commit, after `git pull`.
- [ ] **Start CI by hand on `main` after that merge.** The run of a merge that a pull request already tested, or
      that changed only texts, skips the builds and the tests on real systems, and is green all the same.
      The release workflow does not accept that run: it wants a run in which every job ran and passed, none
      skipped (`scripts/ci-full-run.mjs`). A run started by hand always runs everything, and it counts like a
      run for a push:

      ```bash
      gh workflow run ci.yml --ref main
      gh run watch "$(gh run list --workflow ci.yml --event workflow_dispatch --limit 1 --json databaseId --jq '.[0].databaseId')"
      ```

      The summary of the job "What changed" in each CI run says which of the two it was. The commit of a
      release usually changes the version and the changelog, which are code, so this step is seldom needed.
- [ ] **The versions are equal:** `[workspace.package] version` in `Cargo.toml`, `version` in
      `desktop/package.json`, `desktop/package-lock.json` and the entry of `spidercleaner` in `Cargo.lock`.
      Check with:

  ```bash
  node scripts/release-version.mjs --tag vX.Y.Z
  ```

  It prints the version, or names what differs. The workflow never rewrites a version.
- [ ] **`CHANGELOG.md` has the entry** `## X.Y.Z (date)` with a bold one-line summary. It has a part
      **Before you update** when the user must do something. The text of "Unreleased" has moved into it. This
      entry becomes the release notes and "What's new" in the app.
- [ ] **Dependencies are current:** every version was looked up at its source (crates.io, npm, the releases
      of each GitHub Action), not written from memory, and `cargo audit` and `npm audit --omit=dev` are clean.
      **Look at `.cargo/audit.toml`:** each advisory it lets pass names the condition under which it is
      taken out. Check that condition, and take the entry out when it is met (`SECURITY.md`, "Known
      advisories", changes with it).
      **`rust-toolchain.toml` names the newest stable Rust**
      (`https://static.rust-lang.org/dist/channel-rust-stable.toml`). Dependabot watches that file and opens
      a pull request for a newer one, but only on Mondays: look once by hand. Four pins Dependabot does not
      see: the Node version in `.node-version`, which every workflow job that sets Node up reads (the
      newest release of that major: `https://nodejs.org/dist/index.json`), `ACTIONLINT_VERSION` with its
      checksum in `.github/workflows/ci.yml`, `rust-version` in
      `Cargo.toml`, and the Playwright image of the job `window-layout` and of the job `layout` in `pages.yml`, with the library in `release-files.yml` (the tag, its digest and
      `PLAYWRIGHT_VERSION` in `ci.yml`, all three the newest stable `playwright-core`: `npm view
      playwright-core version`, then `docker buildx imagetools inspect mcr.microsoft.com/playwright:vX.Y.Z-noble`
      for the digest). After a change of dependencies run `node scripts/third-party-notices.mjs` and commit the
      file.
- [ ] **Screenshots are current.** `screenshots/` shows the app as it is now: `desktop/` from a development
      build with sample applications, `windows/` and `linux/` from a release build on a test machine with dummy
      applications only. Never the applications of a computer somebody uses. When a screen changed, run the
      two picture scripts again too (`docs/assets`, `Website/images`).
- [ ] **When a screen or `desktop/src/styles.css` changed: measure the window** in a small size and at 200
      percent, before the push. CI does the same in the job `window-layout`, but a finding there costs a
      push. On the Linux test VM, in the Playwright image the job names (`desktop/tests/window-measure.mjs`
      has the three commands at its top). It ends with "Nothing found at 100 and at 200 percent." It
      measures Chromium, not the web view of each system: look at the window on each system too.
- [ ] **The README is current:** it says what this version does and what was tested where, every link and
      picture in it opens, it holds no secret and no private detail, and it ends with the copyright line.
- [ ] **The website** says the same as the README, and its download links fit the file names above.
- [ ] **When `Website/` changed: measure its pages** from 320 to 1440 px, before the push
      (`scripts/website-measure.mjs` has the two commands at its top; the workflow `Website` runs it as
      its job `layout` and publishes only when it passed). It ends with "Nothing found from 320 to 1440 px". Chromium only.
- [ ] **No secrets** in what will be pushed: `gitleaks detect` is clean. `.gitleaksignore` names the public
      update key by its line in `tauri.conf.json`: the line number must fit.
- [ ] **The updater settings did not change by accident.** `plugins.updater.pubkey` and `endpoints` in
      `desktop/src-tauri/tauri.conf.json` are the same as in the last release. A changed public key cuts every
      installed app off from updates.

Parts 2 and 3 are not run before every tag. The workflow builds the packages from nothing, and its job `files`
installs and opens them on every system ("Tag", below). Run a part by hand when its check names a change of this
release, or to look for the cause when `files` fails.

### 2. Linux, on the Linux test VM

Copy the sources to the VM without `Keys/`, `CLAUDE.md`, `.env`, `.git`, `node_modules` and `target`, then on
the VM:

```bash
sh scripts/release-build-linux.sh _vm/release/pkg            # builds the .deb and the AppImage on Ubuntu 24.04
sh scripts/release-check-deb.sh _vm/release/pkg/SpiderCleaner_X.Y.Z_amd64.deb X.Y.Z
sh scripts/release-trial-linux.sh _vm/release/pkg            # ubuntu:24.04, ubuntu:26.04, debian:13
sh crates/adapter-linux/tests/real/run.sh                    # the adapter against real dpkg, apt and Flatpak
sh scripts/real-linux-app.sh                                 # the apt flow through the app
```

- [ ] `release-check-deb.sh` says the package is in order.
- [ ] `release-trial-linux.sh` ends with "All trials passed". For each system it installs the `.deb` with apt,
      checks the program, the desktop entry, the icons and the polkit action, asks a running polkitd about the
      action, starts the app on a virtual display, takes a picture and removes the package again. Then it
      starts the AppImage on a system without WebKitGTK.
- [ ] Look at the six pictures in `_vm/release/pkg/trial/`: the window shows the Applications list, with text,
      not an empty window.
- [ ] The two real tests pass. The adapter test (`run.sh`) makes two passes in each container: first with
      a stand-in for `pkexec` that proves the exact command, then with the real `pkexec`, a real polkitd and
      the action file the `.deb` ships, where a rule that exists only in that container answers for the
      tester. The app flow test (`real-linux-app.sh`) and the update trial use the stand-in only.
- [ ] **When the updater, the bundle settings or Tauri changed, both update trials are due:** this one and
      the one on Windows (part 3). Here: `sh scripts/update-trial-linux.sh _vm/update-trial`
      ends with "Update trial passed: .deb and AppImage". Look at the pictures it writes.
- [ ] **By hand, on a Linux desktop** (not possible in a container): install the `.deb`, uninstall one harmless
      package through the app, and read the password dialog. It must name `/usr/bin/dpkg` and say "Authentication
      is required to run the package manager dpkg as administrator". Cancel once and see "cancelled".
- [ ] Remove the build afterwards when the disk is short (the script's header says how).

What a `.deb` user gets and an AppImage user does not: the polkit action. It only changes the words of the
password prompt. With the AppImage the prompt is the system's own text for `pkexec`. Uninstalling works the same.

### 3. Windows, on the Windows test VM

Copy the sources without `Keys/`, `CLAUDE.md`, `.env`, `.git`, `node_modules` and `target` to
`C:\work\SpiderCleaner`, then over SSH:

```powershell
cd C:\work\SpiderCleaner\desktop
npm ci
npm test
npm run tauri -- build --ci --bundles nsis
cargo test --release -p spidercleaner-adapter-windows -p spidercleaner-winsys -- --test-threads=1   # with SPIDERCLEANER_REAL_TESTS=throwaway-machine
pwsh -File ..\scripts\release-trial-windows.ps1 `
  -Installer C:\work\SpiderCleaner\target\release\bundle\nsis\SpiderCleaner_X.Y.Z_x64-setup.exe `
  -Out C:\work\SpiderCleaner\_vm\shots
```

- [ ] The trial script prints only lines that start with `ok` or `note`, and ends with "nothing of SpiderCleaner
      is left on this machine". It holds `C:\work\_gui.lock` while it runs.
- [ ] Look at `_vm\shots\release-trial-windows.png`: the Applications list of the VM, SpiderCleaner itself not
      offered for uninstall.
- [ ] By hand in the desktop session: uninstall one dummy application through the app and read the
      confirmation. It shows the program that will be started.
- [ ] **When the updater, the bundle settings or Tauri changed, both update trials are due:** this one and
      the one on Linux (part 2). Here:
      `pwsh -File scripts\update-trial-windows.ps1 -Source <scratch copy> -Out C:\work\SpiderCleaner\_vm\update-trial`.
      It ends with "Update trial passed" and "nothing of SpiderCleaner is left on this machine". It needs
      the desktop: when another session holds `C:\work\_gui.lock` it stops at once, before any build, and
      names the holder. Wait and run it again. If the lock was taken during the builds, `-SkipBuild` with
      the same `-Out` runs only the second half.
- [ ] **From the second release on:** install the previous release, let it update itself to the new one and
      see the new version in About. That needs the published release, so it is done right after publishing
      (see "After publishing").

The installer is not code signed. On a first install Windows shows SmartScreen ("Windows protected your PC").
That is expected. [What SpiderCleaner does](features.md), `SECURITY.md` and the changelog say so. The README
says so too, under "Quick start", with the way on: "More info", then "Run anyway".

### 4. macOS

Nobody starts a release build with the released identifier on a Mac in daily use. So before a tag, macOS is
covered only by:

- [ ] The job "Test (macos-26)" in CI is green for the commit, and the log of its step "Real macOS: cargo
      test (macOS adapter, release build, real tests)" shows the dummy application going to the Trash.
- [ ] The jobs "Build macOS (universal, unsigned)" and "Sign and pack macOS" of a dry run built the app and
      the dmg.

The real test on a Mac is the owner's, with the released app: [testing-on-macos.md](testing-on-macos.md). He
ran it for 0.1.0 on 2026-12-25 and 26. Run it again after every release that changes the macOS part.

## Tag

```bash
git switch main && git pull
git tag -a vX.Y.Z -m "SpiderCleaner X.Y.Z"
git push origin vX.Y.Z
gh run watch
```

The workflow, in order:

| Job | What it does | Token and secrets |
| --- | --- | --- |
| `check` | Tag equals the version in the sources, changelog entry there, About links on, third-party notices there, this repository is the one the app asks for updates, commit on `main`, the tag has no published release yet, and CI ran in full for it and passed: a run for a push or a run started by hand, every job passed and none skipped (the weekly run, which only audits, and the run of a push that changed only texts do not count) | Read only |
| `build` | Windows installer on `windows-latest`. `.deb` and AppImage on `ubuntu-24.04`. Checks the `.deb`. | Read only, no secrets |
| `macos` | Universal app on `macos-26`, not signed. npm, cargo and the Tauri CLI run here. | Read only, no secrets |
| `macos-package` | Takes that app. Signs it (hardened runtime, no entitlement), notarizes and staples it, makes a plain dmg and signs, notarizes and staples that too. No checkout, no npm, no cargo: only tools of macOS run next to the certificate. | `desktop-release`: certificate and App Store Connect key |
| `sign` | Signs the four packages for the updater, writes `latest.json`, checks it the way the app will, writes `SHA256SUMS.txt` | `desktop-release`: `UPDATE_SIGNING_KEY` |
| `files` | Installs and opens the signed files (`.github/workflows/release-files.yml`), each system in a job of its own. Every one starts with the released version before, with settings that are not the defaults, and installs the new file over it: the window must open, and settings and data must be as they were. **Linux** (Ubuntu 24.04 and 26.04, Debian 13): apt installs and removes the `.deb`, a running polkitd knows its action, the AppImage opens, and through the window of the new version a leftover that the old one had moved is restored, a dummy package is uninstalled, a second start ends by itself and a link reaches the browser's opener. **macOS:** the app from the dmg, accepted by Gatekeeper, and the same app in the `.app.tar.gz`; its window is only looked at. **Windows:** the installer, the list, the details of an application, About with the new version, and the uninstaller. | Read only, no secrets |
| `draft` | Makes the draft release, uploads seven files, downloads them again and checks them again. The text of the release says first which file is for which system, then what the changelog says about the version. | Write access to releases. No secrets. |

Nothing is published when a job fails. When only the service failed (no free runner, the network), start that job
alone: `gh run rerun <run id> --failed`. When `files` found a fault, fix it and use the next patch version.

The check can also be run on a published release, to try a change of its scripts:
`gh workflow run release-files.yml -f version=X.Y.Z`.

## Look at the draft, then publish

- [ ] The run is green. Its summary lists the packages and their sizes.
- [ ] The draft holds exactly seven files, named as in the table at the top.
- [ ] The release notes say first which file is for which system, then the changelog entry follows.
- [ ] `latest.json` (download it from the draft) names version `X.Y.Z` and nine platform keys:
      `windows-x86_64`, `windows-x86_64-nsis`, `linux-x86_64`, `linux-x86_64-appimage`, `linux-x86_64-deb`,
      `darwin-aarch64`, `darwin-x86_64`, `darwin-aarch64-app`, `darwin-x86_64-app`.
- [ ] The log of the `macos-package` job shows `status: Accepted` from the notary service twice (the app, the
      dmg) and "accepted" from `spctl` for the app and for the dmg.

Publish:

```bash
gh release edit vX.Y.Z --draft=false --latest
```

For a version with a hyphen (`v0.2.0-rc.1`) use `--prerelease` in place of `--latest`. A prerelease is never
"latest", so installed apps do not see it.

**A published release is not changed afterwards.** Installed apps may already have read it. When something is
wrong, release a new version.

## After publishing

- [ ] `curl -sL https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest/download/latest.json` shows
      the new version.
- [ ] The checksums on the release page are those of the run (`SHA256SUMS.txt`). The files were installed and
      opened before publishing (job `files`): that is not done again.
- [ ] **From the second release on:** an install of the previous version, on Windows and as a `.deb` and as an
      AppImage in a throwaway system, finds the update, downloads it in the background, shows "Restart to
      update" and is the new version after the restart. The first release cannot show this with the real key
      and the real address: there is nothing to update from. The update trial showed the same steps with a
      throwaway key and a feed on the test machine. So the second release is the first proof with the real
      key, on GitHub, and on macOS at all, and it must be watched. **Watched for 0.2.0 on 2026-12-26:** the
      released 0.1.0 asked the feed 30 seconds after its start, downloaded 0.2.0, showed "Version 0.2.0 is
      ready" and "Restart to update", and was 0.2.0 after one press, on Windows 11 (no system prompt showed)
      and in an `ubuntu:24.04` container as a `.deb` (a stand-in for pkexec, asked once for `dpkg -i`) and
      as an AppImage (the file became the 0.2.0 file, byte for byte). The downloads had the checksums of
      `SHA256SUMS.txt`. Not watched: macOS, and a real password prompt for the `.deb` update.
- [ ] The owner's test on a Mac: [testing-on-macos.md](testing-on-macos.md). Done for 0.1.0 on 2026-12-25
      and 26 (the result is on that page). Do it again after a release that changes the macOS part.
- [ ] The website and the README show the new version where they name one.
- [ ] `CHANGELOG.md` has a fresh, empty `## Unreleased` on top.

## When something goes wrong

| What happened | What to do |
| --- | --- |
| `check` says the sources are not ready (versions, changelog, About links, notices, repository) | A tag is final (the ruleset lets nobody move or delete one). Fix the sources on `main` and release the next patch version: nothing of the failed one was published. Run `node scripts/release-version.mjs --tag vX.Y.Z --repository Fahed-Alhammadi/SpiderCleaner` before tagging, so this does not happen. |
| `check` says CI did not pass | Wait for CI on `main`, then `gh run rerun <id> --failed`. If it says that no run had every job, the last push changed only texts or merged a pull request that had passed: `gh workflow run ci.yml --ref main`, wait for green, then `gh run rerun <id> --failed`. |
| The `.deb` check fails | Read its one line. Fix the sources and release the next patch version. |
| A macOS job was cancelled after 15 minutes, with "The job was not acquired by Runner of type hosted" | GitHub had no free macOS runner. Nothing was published, and the tag stays. Run only the failed jobs again: `gh run rerun <id> --failed`. The packages of the jobs that passed are used again. Do it within 3 days: the packages of the build jobs are kept on the run for 3 days. Never use "Re-run all jobs" on the run of a release that is already published: the job `check` refuses it, and nothing must be signed a second time. |
| Notarization or stapling fails | Apple's service is sometimes slow. `gh run rerun <id> --failed` runs the failed jobs again. |
| The import of the signing certificate fails (`security import`) | The secret `MACOS_CERTIFICATE_P12` is not the base64 text of the `.p12`, or the password does not fit. Set both again as in "The repository on GitHub", step 4, then `gh run rerun <id> --failed`. |
| A job says a secret is not set | The environment `desktop-release` is missing or empty, or the secret was set for the repository and not for the environment. Step 4 again, then `gh run rerun <id> --failed`. |
| A pull request of Dependabot is red at "Third-party notices are up to date" | Write the file again on its branch: "A pull request of Dependabot". |
| `sign` says the key does not match | The secret `UPDATE_SIGNING_KEY` is not the key whose public half is in `tauri.conf.json`. Do not change the public key. Set the secret again from `Keys/UPDATE_SIGNING_KEY.pem`. |
| The draft is wrong | Delete the draft (`gh release delete vX.Y.Z`, the tag stays). If running the workflow again cannot cure it, fix the sources and release the next patch version. A draft was never seen by an app. |
| A published release is broken | Publish a fixed version with a higher number. Until then you can mark the older release as latest again: `gh release edit vOLD --latest`. Apps that already updated stay on the broken one until the fix. |
| The update key leaked | Stop, and publish nothing in a hurry. Installed apps trust only the old key, so the way out is one bridge release that is signed with the old key and carries the new public key. Only after users had time to take it are releases signed with the new key. |

## What the workflow does not do

- It does not publish. A person does.
- It does not sign the Windows installer (owner's decision: no Windows code signing).
- It does not press anything in the Mac app, and answers no password prompt. What only a person can see is on
  [testing-on-macos.md](testing-on-macos.md) and in part 2 above.
- It does not build for ARM on Windows or Linux.
- It makes no build provenance attestation. `SHA256SUMS.txt` lets a person compare a download.
- The AppImage tools are downloaded by Tauri during the build, from releases that are not pinned. They run in
  the `build` job, which has no secrets and a read-only token.

## What was tried, and what was not (2026-12-25)

Tried by hand, with trial builds of version 0.1.0 that were deleted afterwards:

- **Linux:** `.deb` and AppImage built in an `ubuntu:24.04` container. The `.deb` was installed with apt in
  fresh `ubuntu:24.04`, `ubuntu:26.04` and `debian:13` containers. Files, desktop entry and polkit action were
  checked, polkitd was asked about the action, the app was started on a virtual display and the package was
  removed again. The AppImage was started on the same three systems. The polkit action in these trial packages
  had its comment repaired by hand first. The file in the sources was repaired the same day.
- **Windows:** the NSIS installer was built on the Windows test VM, installed for the current user into
  `%LOCALAPPDATA%\SpiderCleaner`, started, its list of 20 applications read, and removed with its own
  uninstaller. The uninstaller keeps the app's data folder; the trial removed it.
- **macOS (before the first push):** an unsigned universal app was built (Apple silicon and Intel in one file, identifier and version
  checked in its `Info.plist`). It was never started, and it was deleted.
- **latest.json:** written from these four trial packages, signed with a throwaway key that was deleted, and
  checked by `scripts/verify-update.mjs` and, independently, by the `minisign` program.
- **The steps of the two macOS jobs that need no certificate,** with a dummy: a folder named
  `SpiderCleaner.app` that holds a universal program compiled from one line of C and a small library, with
  an identifier under `com.example`. Not the app, and never started. The text of the steps was taken out of
  `release.yml` unchanged and run with `/bin/bash` 3.2 as the runner does (`-eo pipefail`), on macOS 27.
  The check of the `macos` job passed and refused a wrong identifier, a wrong version and an app without
  the Intel part. The tar kept the "may be run" bit and carried no extended attribute. The unpack step, the
  signing loop with the ad-hoc identity (every program file first, then the bundle;
  `codesign --verify --deep --strict` passed), the dmg from `hdiutil` (format UDZO, checksum valid, mounted
  read-only: the app and the link to `/Applications`), and the `.app.tar.gz` for the updater (unpacked again:
  the same files, signature still valid) all passed. The retry of `hdiutil` was seen with a stand-in that
  fails twice (third try passed) and one that always fails (stopped after five tries). Then, in a Linux
  container, the steps of the `sign` job and the file check of the `draft` job ran on that archive and three
  dummy packages: four signatures with a throwaway key, `latest.json` with nine keys, the check, and
  `SHA256SUMS.txt` over six files. All of it was deleted afterwards. On macOS 27 `hdiutil create` prints
  that it is deprecated in favour of `diskutil image create`. It still works.

Tried again on the same day with the sources as they are before the first push: the Linux build, the package
check and the trials on the three systems passed with the polkit file from the sources, and on Windows the whole
flow ran in the window of a release build with dummy programs. It ran once more after the review fixes, with
a dummy that keeps its uninstaller in its own folder and a program running in that folder
(`screenshots/windows`, `docs/architecture.md` 13.16).

**The update trial, 2026-12-25.** Two builds of the app from one copy of the sources, 0.1.0 and 0.1.1, with a
public key made for the run and a feed on the test machine itself (`tauri build --config`), the newer one signed
with that key. In each case the installed 0.1.0 asked the feed 30 seconds after its start, downloaded the
package in the background, showed "Version 0.1.1 is ready" and "Restart to update", and after one press was
0.1.1 and running again:

| Package | Where | What showed it |
| --- | --- | --- |
| `.deb` | `ubuntu:24.04` container, virtual display | `dpkg` reports 0.1.1. The updater asked `pkexec` once, for `dpkg -i <the downloaded package>` (a stand-in for pkexec: the trial starts no polkitd in its container). |
| AppImage | the same container, another user | The file of the running AppImage became the 0.1.1 file, byte for byte, and no rights were asked for. |
| NSIS installer | Windows test VM, desktop session | The entry of the installed program and the program file say 0.1.1, and the app runs again. |

The trial packages were deleted. Not shown by it: the real key and the address on GitHub (the check
`scripts/verify-update.mjs` covers the key and the file names), the real `pkexec` and the password prompt for
the `.deb` update on Linux, and macOS. The real `pkexec` with a real polkitd runs only in the adapter's real
test (its second pass), for an uninstall, never for an update.

**After the first push, 2026-12-25.** The repository exists, CI ran, and the macOS binding
(`crates/adapter-macos/src/real.rs`) ran for the first time, in the job `real-macos` on a GitHub-hosted Mac
(the same tests are steps of the macOS test job since 2026-12-26):

- Dummy applications in `~/Applications` and in `/Applications` were moved to the Trash by the system, with
  their content.
- Launch Services answered the question whether it knows the application elsewhere: yes with a second copy,
  no after that copy was removed.
- A dummy that was running was refused and not closed.

The first CI run was green on its third attempt: the macOS test job was cancelled twice, because GitHub
had no free runner for it. The settings of the repository were made and read back (see "The repository on
GitHub").

**The first tag, 2026-12-25.** CI was green with all 12 jobs for the commit that was tagged (run
51823374175, first attempt). The dry run of the release workflow before it (51816100852) was green on its
third attempt, after two cancelled macOS jobs. The run for the tag `v0.1.0` (51825377046) was green on the
first attempt, and it was the first run of all of this:

- The environment `desktop-release` was given to the tag, in the jobs `macos-package` and `sign`.
- The certificate was imported, and the app and the dmg were signed with the Developer ID.
- The notary service answered "status: Accepted" twice, both were stapled, and `spctl` accepted the app
  and the dmg ("source=Notarized Developer ID").
- The four packages were signed with the real update key, and `latest.json` passed the check the app does.
- The draft held seven files. The owner published it at 18:35 UTC.

The job `macos-package` waited ten minutes for its runner in that run. After fifteen GitHub cancels a job
(see "When something goes wrong").

Not tried, because it needs a second release or a person:

- An update with the real key from a published release, and any update on macOS.
- "Re-run all jobs" on a release run.
- The password dialog of polkit on a Linux desktop.
- SmartScreen on a first install on Windows.
- On macOS, on that day: the refusal for a missing App Management permission, Full Disk Access, "Put Back" in
  the Trash, and the packaged app on a Mac in daily use.

**After the release, 2026-12-25 and 26: the owner's test by hand.** He went through
[testing-on-macos.md](testing-on-macos.md) with the released 0.1.0 on his own Mac in daily use, with the dmg
downloaded in a browser and with applications he chose. Reported as working: Gatekeeper accepted the app and
it started, an application was uninstalled and lay in the Trash, "Put Back" returned it, leftovers were moved
to the recovery folder, "Restore" put one back, "Delete for good" removed three items with a consistent
journal, and the reload keys did not load the window again. Still not seen on macOS: the refusal for a
missing App Management permission with its "Open Settings" hint (macOS refused nothing), Full Disk Access, an
update, a full disk and VoiceOver. It was one Mac and one person. Linux and Windows have automatic tests on a
real system. macOS has the hosted runner and this one test by hand ([architecture.md](architecture.md),
13.25).
