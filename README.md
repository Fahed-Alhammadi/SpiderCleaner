<h1 align="center">
  <a href="https://fahed-alhammadi.github.io/SpiderCleaner/"><img src="docs/assets/header.png" alt="SpiderCleaner in three steps. Uninstall: an example app goes through the system uninstaller and is checked again. Review: three leftovers, of which only the verified cache is selected. Recover: the cache sits in a recovery folder and can be restored." width="100%"></a>
</h1>

<p align="center">
  <b>Uninstall an app, see what it left behind, and keep a way back.</b><br>
  A free desktop app for macOS, Linux and Windows.
</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/SpiderCleaner/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/SpiderCleaner/actions/workflows/ci.yml/badge.svg?branch=main&event=push" alt="CI status"></a>
  <a href="https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/SpiderCleaner?label=release&color=185AA6" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/for-macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-111923" alt="For macOS, Linux and Windows">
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
to delete them, but you cannot see why a file was picked, and a wrong pick is gone for good. SpiderCleaner does
this slowly and in the open: the system uninstalls the app, SpiderCleaner checks that it is gone, shows each
leftover with the reason, and moves what you choose into a recovery folder that you can restore from.

> **Status:** an early release (0.2.x). On Linux and on Windows a release build was tested on a real system, with
> dummy applications that the tests installed themselves. **On macOS** its part ran on a test Mac hosted by
> GitHub, with dummy applications, and the author tested the released 0.1.0 by hand on his own Mac: one Mac,
> one person. Icons and sizes (0.2.0), sorting and the install date (0.2.1) were tested in a real window on Linux and
> Windows. On the author's Mac the released 0.2.1 showed sizes, sorting and the filter, but a letter in place
> of each application's icon. Version 0.2.2 corrects that: the author saw the icons on that Mac after its update to 0.2.2. Version 0.2.3 is a
> security fix in two libraries on Linux, and 0.2.4 one in a library there. [Features and limits](docs/features.md) says what was tested where.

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

Download the file for your system from the
[latest release](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest). `X.Y.Z` is the version.

| System | File | Then |
| --- | --- | --- |
| macOS 15 or later, Apple silicon and Intel | `SpiderCleaner_X.Y.Z_universal.dmg` | Open it and drag SpiderCleaner into Applications. Signed and notarized. |
| Windows 11, 64-bit | `SpiderCleaner_X.Y.Z_x64-setup.exe` | Run it. It installs for your user only. |
| Ubuntu 26.04 and 24.04, Debian 13, 64-bit | `SpiderCleaner_X.Y.Z_amd64.deb` | `sudo apt install ./SpiderCleaner_X.Y.Z_amd64.deb` |
| The same Linux systems, without installing | `SpiderCleaner_X.Y.Z_amd64.AppImage` | `chmod +x SpiderCleaner_X.Y.Z_amd64.AppImage`, then start it |

Then open SpiderCleaner, choose an application and press Uninstall. Nothing is removed before you confirm it in a
dialog of the system.

- **Windows:** the installer is not code signed, so Windows shows SmartScreen ("Windows protected your PC") on a
  first install. Choose "More info", then "Run anyway". To be sure the file is the project's, compare it with
  `SHA256SUMS.txt` of the release.
- **Linux:** the `.deb` also brings the words of the password prompt. If the AppImage says that FUSE is missing,
  start it with `APPIMAGE_EXTRACT_AND_RUN=1 ./SpiderCleaner_X.Y.Z_amd64.AppImage`.
- **Updates:** the app looks for a new version by itself and never restarts by itself.
- There is no build for ARM on Windows or Linux, and no MSI.

> [!IMPORTANT]
> **macOS has fewer automatic tests than the other two.** Its uninstall ran on a test Mac hosted by GitHub, with
> dummy applications. The author then tested the released 0.1.0 by hand on his own Mac in daily use: one Mac,
> one person. Start with an application you can do without. It goes to the Trash, not away.

To build from source and try the whole flow with sample data, see
[Building and testing](docs/development.md). A development build cannot act on the apps or folders of your
computer: [why](docs/safety.md#development-builds-cannot-touch-real-apps).

## Features

The pictures show the app's interface with **sample data**. Every application in them is made up. What a release
build does on a real system differs per system: the table below says what.

### Uninstall the proper way

<img src="docs/assets/feature-uninstall.png" alt="The list of sample applications with their sizes. Beside it the result of an uninstall: Verified removed, Brightmere Calendar, with the buttons Look for leftovers and Done." width="100%">

- One list of applications, each with its own icon, size, version, source and the reason when one cannot be uninstalled.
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
| Tested on a real system | **Yes, partly by hand.** On a test Mac hosted by GitHub, with dummy applications. And once by hand: the released 0.1.0 on the author's own Mac in daily use. | **Yes**, with dummy packages, on Ubuntu 26.04, 24.04 and Debian 13, through the real `pkexec` and polkit. Snaps were read from recorded output only. | **Yes**, with dummy programs on a Windows 11 test machine. One MSI product was removed too: a dummy made for the test, installed for the current user. |

**About macOS, plainly.** On 2026-12-25 the part that asks macOS ran for the first time, on a test Mac hosted by
GitHub. The system moved dummy applications to the Trash with their content, from `~/Applications` and from
`/Applications`. macOS answered whether it knows a second copy: yes while one existed, no after it was removed.
A dummy that was running was refused and not closed. On 2026-12-25 and 26 the author tested the released
0.1.0 by hand on his own Mac in daily use ([the list](docs/testing-on-macos.md)): the uninstall, "Put Back"
in the Trash, the move of leftovers, "Restore" and "Delete for good" worked. It was one Mac and one person.
Not seen: the refusal when the App Management permission is missing, and Full Disk Access.

Not seen by anybody yet: the password dialog of a Linux desktop, a prompt for administrator rights on Windows
(so also the uninstall of an MSI product for all users), and a vendor's real MSI product. The update from the
released 0.1.0 to 0.2.0 and from 0.2.0 to 0.2.1 was watched on Windows and on Linux on the day of each release.
On macOS the author's Mac updated itself to 0.2.0 and to 0.2.1 on 2026-12-27. Both times the Dock showed
a second icon until the app was opened again. Version 0.2.1 corrects that from the update after it: the update from 0.2.1 to 0.2.2 on that Mac
left one icon in the Dock (2026-12-27, one Mac, one person).

[**See the full list of features**](docs/features.md), with what was tested where and what this version does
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

The released app contacts GitHub to look for an update, and nothing else. A development build contacts nothing:
its update check is switched off. [How it works](docs/how-it-works.md) follows one uninstall step by step.

## Documentation

| | |
| --- | --- |
| [Features and limits](docs/features.md) | What each system lists and can uninstall, what was tested where, and what this version does not do |
| [How it works](docs/how-it-works.md) | One uninstall step by step, the parts of the program, what it contacts |
| [How SpiderCleaner decides](docs/safety.md) | The kinds of evidence, the exact-identifier rule, how each system uninstalls, what is never touched |
| [Building and testing](docs/development.md) | What you need, the commands, where things are |
| [Releasing](docs/releasing.md) | The checklist before a tag, what the release workflow does, what was tried |
| [Testing on a Mac](docs/testing-on-macos.md) | The test by hand with the released app, step by step, and its result |
| [Getting help](SUPPORT.md) | The usual problems and what to try first |

## Screenshots

All pictures show version 0.2.1 with sample data; 0.2.2 to 0.2.4 look the same. The applications in them are made up. The picture at the
top is a drawing of the idea, not a picture of the app. The three pictures under Features are the app's own
interface, drawn by a browser at double size so that they are sharp: they are not window screenshots
([how they are made](docs/development.md#the-pictures)). The window screenshots below come from a development
build on macOS.
Pictures of a release build with dummy applications are in
[`screenshots/windows`](screenshots/windows) (the whole flow: uninstall, leftover, move, restore, a folder
that is in use, a Windows Installer product, a delete for good, and a folder that holds a mounted drive) and [`screenshots/linux`](screenshots/linux) (a package through the password prompt's
stand-in, then a Flatpak with its leftover, the move and the restore).

<details>
<summary>More pictures</summary>

| | |
| --- | --- |
| <img src="screenshots/desktop/01-applications.png" alt="The list of sample applications with version, source, size and status." width="100%"> | <img src="screenshots/desktop/03-uninstall-confirmation.png" alt="The system dialog that asks before an uninstall, with name, version, identifier and the number of the plan." width="100%"> |
| <img src="screenshots/desktop/12-not-removed.png" alt="An uninstall that failed: Not removed, the exit code of the uninstaller, and no leftovers offered." width="100%"> | <img src="screenshots/desktop/13-history.png" alt="The history of jobs with their outcomes: three completed and one failed." width="100%"> |
| <img src="screenshots/desktop/14-settings.png" alt="Settings: appearance, automatic updates, the row All releases, the sample data group and About." width="100%"> | <img src="screenshots/desktop/15-about.png" alt="About SpiderCleaner with the icon, the version, and the first rows: help, feedback, the website, the source code and What's new." width="100%"> |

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
