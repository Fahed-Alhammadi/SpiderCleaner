<h1 align="center">
  <a href="https://fahed-alhammadi.github.io/SpiderCleaner/"><img src="docs/assets/header.png" alt="SpiderCleaner in three steps. Uninstall: an example app goes through the system uninstaller and is checked again. Review: three leftovers, of which only the verified cache is selected. Recover: the cache sits in a recovery folder and can be restored." width="100%"></a>
</h1>

<p align="center">
  <b>Uninstall an app, see what it left behind, and keep a way back.</b><br>
  A free desktop app for macOS, Linux and Windows. In development, not released yet.
</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/SpiderCleaner/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/SpiderCleaner/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-not%20released-111923" alt="For macOS, Linux and Windows. Not released yet.">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-185AA6" alt="MIT License"></a>
</p>

<p align="center">
  <a href="#quick-start"><b>Quick start</b></a> ·
  <a href="https://fahed-alhammadi.github.io/SpiderCleaner/">Website</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SUPPORT.md">Get help</a>
</p>

---

You remove an app, and months later its caches, settings and helper files are still on your disk. Cleaning tools offer
to delete them, but you cannot see why a file was picked, and a wrong pick is gone for good. SpiderCleaner is meant to
do this slowly and in the open: the system uninstalls the app, SpiderCleaner checks that it is gone, shows each
leftover with the reason, and moves what you choose into a recovery folder that you can restore from.

> **Status:** nothing is released, and there is no download. The app is built for macOS, Linux and Windows. On
> Linux and on Windows a release build was tested on a real system, with dummy applications that the tests
> installed themselves. The part for macOS was tested with made-up systems only and has **not run on a real Mac
> yet**. A development build works on **sample data** only: made-up applications in a test folder.

## Contents

- [Why SpiderCleaner](#why-spidercleaner)
- [Quick start](#quick-start)
- [Features](#features)
- [How it works](#how-it-works)
- [Documentation](#documentation)
- [Screenshots](#screenshots)
- [Development](#development)
- [Security](#security), [support](#support), [contributing](#contributing) and [license](#license)

## Why SpiderCleaner

These are the rules the app is built on. They are written down before the code, so that the code can be checked
against them.

- **The system's own uninstaller first.** SpiderCleaner starts the method your system has for that app. It does not
  delete program files by hand.
- **Check before cleaning.** It asks the system again whether the app is gone. If not, or if that is unclear, it stops
  and touches nothing else.
- **Moved, not deleted.** Chosen leftovers go to a recovery folder. Restore puts them back where they were.
- **Nothing preselected except verified caches.** Settings and data are your choice. Shared and uncertain entries
  cannot be chosen at all.
- **Private.** No account, no advertising, no telemetry. The list of your apps stays on your computer.

## Quick start

There is nothing to install yet. You can build the app from source and try the whole flow with sample data: about a
dozen made-up applications in a test folder. The window of a development run was looked at on macOS. On Linux and
Windows the same flow runs in the tests.

You need Node.js 26, Rust through [rustup](https://rustup.rs), and what Tauri needs on your system
([Building and testing](docs/development.md#what-you-need) lists it).

```bash
git clone https://github.com/Fahed-Alhammadi/SpiderCleaner.git
cd SpiderCleaner/desktop
npm ci
npm run tauri:dev
```

Run the tests from the project folder:

```bash
cargo test --workspace
```

> [!IMPORTANT]
> A development build cannot act on the apps or folders of your computer, and there is no switch for that. It works
> on made-up applications in a test folder below its own data folder, and a banner says so on every screen. See
> [Development builds cannot touch real apps](docs/safety.md#development-builds-cannot-touch-real-apps).

## Features

The pictures show the app's interface with **sample data**. Every application in them is made up. What a release
build does on a real system differs per system: the table below says what.

### Uninstall the proper way

<img src="docs/assets/feature-uninstall.png" alt="The list of sample applications. Beside it the result of an uninstall: Verified removed, Brightmere Calendar, with the buttons Look for leftovers and Done." width="100%">

- One list of applications, with version, source and the reason when one cannot be uninstalled.
- The system's own uninstaller removes the application. You confirm it in a dialog of the system first.
- Afterwards SpiderCleaner reads the list again. Only then it says "Verified removed".
- A failed or unclear uninstall is shown as it is, and no leftovers are offered.

### See what stayed behind

<img src="docs/assets/feature-leftovers.png" alt="The leftovers of a removed sample application in groups. The two caches are chosen, as the app starts. The logs, and the settings and data below them, are listed and not chosen. Each entry shows its path, size and the reason." width="100%">

- Leftovers in groups: caches and logs, settings and data, uncertain, protected.
- Each entry says why SpiderCleaner ties it to the application.
- A folder counts only if it carries the exact identifier. A similar name is not enough. On Windows, where
  folders carry no identifier, it is the install folder the program itself named and kept its uninstaller in.
- Only verified caches start chosen. Uncertain and protected entries cannot be chosen at all.

### Keep a way back

<img src="docs/assets/feature-recovery.png" alt="The recovery folder with the two caches of a sample application: original place, application, category, size and date, with the buttons Restore and Delete for good." width="100%">

- Chosen leftovers move into a recovery folder. Nothing is deleted in that step.
- Restore puts an item back where it was. It never replaces something that is there.
- Deleting for good is a separate step with its own dialog. Space is freed only then.
- The history lists every job with its outcome, also the ones that failed.

### What each system can do

| | macOS 15 or later | Linux | Windows 11 |
| --- | --- | --- | --- |
| Listed | Applications in `/Applications` and `~/Applications` | Debian packages with an entry in the application menu, Flatpaks, snaps | Installed programs, for all users and for you |
| Can be uninstalled | Applications that belong to you: the system moves them to the Trash | Debian packages (through the system's password prompt) and Flatpaks of your user | Programs with their own uninstaller, and MSI products |
| Listed only, with the reason | App Store, installer packages, Homebrew, applications of the system | Snaps, Flatpaks for all users, packages the system needs | Entries without a safe uninstall command. Microsoft Store apps are not listed at all. |
| Leftovers that can be moved | Eight places in `~/Library`, by the exact identifier | The data folder of a Flatpak | The install folder a program left in `AppData\Local\Programs`. A folder in `Program Files` is named only. |
| Tested on a real system | **No.** With made-up systems only. | **Yes**, with dummy packages, on Ubuntu 26.04, 24.04 and Debian 13, through the real `pkexec` and polkit. Snaps were read from recorded output only. | **Yes**, with dummy programs on a Windows 11 test machine. One MSI product was removed too: a dummy made for the test, installed for the current user. |

**About macOS, plainly.** The rules for macOS ran in tests against made-up applications and scripted answers of
the system. The small part that really asks macOS was compiled and has never run. Its tests are made for
GitHub's hosted Macs and run there with the first upload of this project. The author tests it by hand on his own
Mac after the first release, with the released app. Until he has, treat the macOS build as unproven.

Not seen by anybody yet: the password dialog of a Linux desktop, a prompt for administrator rights on Windows
(so also the uninstall of an MSI product for all users), a vendor's real MSI product, and an update from a
published release. Trial builds with a throwaway key did update themselves on Linux and Windows.

[**See the full list of features**](docs/features.md), with what was tested where and what the first release will
not do.

## How it works

```mermaid
flowchart LR
    you(["You"]) --> pick["Choose an app"]
    pick --> un["<b>System uninstaller</b><br>removes the app"]
    un --> gone{"Really gone?"}
    gone -- "no, or not sure" --> stop["Stop.<br>Nothing else is touched."]
    gone -- "yes" --> review["<b>Review</b><br>leftovers, each with a reason"]
    review -- "what you chose" --> rec[("Recovery folder")]
    rec -. "restore" .-> back["Back where it was"]
```

SpiderCleaner is a Tauri app. A Rust core holds the rules: what counts as proof that a file belonged to an app, what
may be offered, and what is blocked. The interface is written in React and only shows lists and asks for decisions.
It cannot name paths or run commands by itself.

The released app will contact GitHub to look for an update, and nothing else. A development build contacts nothing:
its update check is switched off. [How it works](docs/how-it-works.md) follows one uninstall step by step.

## Documentation

| | |
| --- | --- |
| [Features and limits](docs/features.md) | What each system lists and can uninstall, what was tested where, and what the first release will not do |
| [How it works](docs/how-it-works.md) | One uninstall step by step, the parts of the program, what it contacts |
| [How SpiderCleaner decides](docs/safety.md) | The kinds of evidence, the exact-identifier rule, how each system uninstalls, what is never touched |
| [Building and testing](docs/development.md) | What you need, the commands, where things are |
| [Releasing](docs/releasing.md) | The checklist before a tag, what the release workflow does, what was tried |
| [Testing on a Mac](docs/testing-on-macos.md) | The test by hand with the released app, step by step |
| [Getting help](SUPPORT.md) | The usual problems and what to try first |

## Screenshots

All pictures show version 0.1.0 with sample data. The applications in them are made up. The picture at the
top is a drawing of the idea, not a picture of the app. The three pictures under Features are the app's own
interface, drawn by a browser at double size so that they are sharp: they are not window screenshots
([how they are made](docs/development.md#the-pictures)). The window screenshots below come from a development
build on macOS. Pictures of a release build with dummy applications are in
[`screenshots/windows`](screenshots/windows) (the whole flow: uninstall, leftover, move, restore, a folder
that is in use, a Windows Installer product, a delete for good, and a folder that holds a mounted drive) and [`screenshots/linux`](screenshots/linux) (a package through the password prompt's
stand-in, then a Flatpak with its leftover, the move and the restore).

<details>
<summary>More pictures</summary>

| | |
| --- | --- |
| <img src="screenshots/desktop/01-applications.png" alt="The list of sample applications with version, source and status." width="100%"> | <img src="screenshots/desktop/03-uninstall-confirmation.png" alt="The system dialog that asks before an uninstall, with name, version, identifier and the number of the plan." width="100%"> |
| <img src="screenshots/desktop/12-not-removed.png" alt="An uninstall that failed: Not removed, the exit code of the uninstaller, and no leftovers offered." width="100%"> | <img src="screenshots/desktop/13-history.png" alt="The history of jobs with their outcomes: three completed and one failed." width="100%"> |
| <img src="screenshots/desktop/14-settings.png" alt="Settings: appearance, automatic updates, the sample data group and About." width="100%"> | <img src="screenshots/desktop/15-about.png" alt="About SpiderCleaner with the icon, the version, What's new, the software license and the third-party licenses." width="100%"> |

A dark set is in [`screenshots/desktop/dark`](screenshots/desktop/dark).

</details>

## Development

Rust and TypeScript, built with [Tauri 2](https://tauri.app). The tests, as CI runs them:

```bash
cd desktop && npm ci && npm run typecheck && npm test && npm run build && cd .. && cargo test --workspace --locked
```

CI also runs `cargo fmt` and `cargo clippy`: [Building and testing](docs/development.md#test-it) has the full list.
[CONTRIBUTING.md](CONTRIBUTING.md) has the setup, how the project is made and a map of the code. Thanks to
[Tauri](https://tauri.app), [React](https://react.dev) and [Vite](https://vite.dev).

## Security

Found a weak spot? Please [report it privately](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories/new),
not in an issue. [SECURITY.md](SECURITY.md) says what happens then, and
[How SpiderCleaner decides](docs/safety.md) what the app is built to prevent.

## Support

Questions and problems go to [GitHub Issues](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues).
[SUPPORT.md](SUPPORT.md) has a few things to look at first. Please leave out your real list of apps and paths with your
user name.

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and please keep to
the [code of conduct](CODE_OF_CONDUCT.md).

## License

SpiderCleaner is free and open source under the [MIT License](LICENSE), and comes without warranty of any kind. The
libraries it is built with keep their own licenses. The website's fonts are under the
[SIL Open Font License](Website/fonts/OFL.txt).

---

© 2026 Fahed Alhammadi. All rights reserved.
