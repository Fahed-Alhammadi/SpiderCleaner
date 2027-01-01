# Security Policy

SpiderCleaner is built to uninstall apps and to move files out of your folders. A mistake in it can cost somebody
their data, so security reports are taken seriously. Thank you for helping keep its users safe.

## Supported versions

Only the [latest release](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest) receives security fixes.
A fix comes as a new version, which the app finds by itself. Reports about the code on the `main` branch are welcome
too.

| Version | Supported |
| --- | --- |
| 0.2.x, the latest release | Yes |
| 0.1.x | No: update to the latest release |
| `main` | Reports welcome |

## Reporting a vulnerability

**Please do not open a public issue, discussion or pull request for a security problem.**

Report it privately through GitHub instead:

1. Go to [Report a vulnerability](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories/new).
2. Fill in the form. Only the maintainer can see it.

What to include:

- The version or the commit, and your operating system and its version.
- Steps to reproduce, or a small proof of concept. A made-up app in a test folder is ideal.
- What an attacker could achieve, and under which conditions. For example: a file with a hostile name, a link placed
  in a folder, an app that lies about its identifier, or a changed update file.

What not to include: the real list of apps on your computer, paths with your user name, or files from your recovery
folder. Replace them with made-up ones.

## What happens next

SpiderCleaner is maintained by one person in their spare time, so these are goals and not guarantees:

- An acknowledgement within **7 days**.
- An assessment, and a fix plan if the report is confirmed, within **30 days**.
- A fix as soon as practical, followed by a published
  [security advisory](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories). You will be credited unless
  you prefer not to be.

Please give us a reasonable chance to release a fix before disclosing the problem publicly.

## Known advisories

None in the latest release. Fixed in 0.2.4 (1 January 2027):

- **RUSTSEC-2026-0752 (`zbus`), Linux only.** A program that offers a service on the message bus can stop answering
  when it adds or removes objects while it answers a call. SpiderCleaner offers one service, the check for a second
  copy of the app. It adds its one object at the start and none later, so we know of no way to cause this in
  SpiderCleaner. Versions up to 0.2.3 have the library with the fault. 0.2.4 has `zbus` 5.19.3, which fixes it.

Fixed in 0.2.3 (31 December 2026):

- **RUSTSEC-2026-0724, RUSTSEC-2026-0740 (`zbus`) and RUSTSEC-2026-0741 (`zvariant`), Linux only.** A program of the
  same user can send a message that cuts SpiderCleaner off from the desktop's message bus, makes it use a lot
  of memory, or makes it stop. Opening links and the check for a second copy of the app can then stop working
  until the app is started again. Versions up to 0.2.2 are affected: update to the latest release. 0.2.3 has
  `zbus` 5.19.2 and `zvariant` 5.15.2, which fix all three.

## Scope

In scope:

- The app for macOS, Windows and Linux (`desktop/`) and the crates it is built from (`crates/`).
- Anything that makes SpiderCleaner move, change or delete a file it should not touch: links that lead out of a
  folder, a file swapped between the review and the move, a wrong match between a leftover and an app.
- A way to start an uninstall or a cleanup that the user did not confirm, also from the app's own web view.
- A way to make a development build act on real apps or real user folders. It must only ever see test data.
- The recovery folder: who can read it, and restoring to a place that was not the original one.
- The update mechanism (the Tauri updater) and the workflows in `.github/workflows/`.
- The project website in `Website/`.

Out of scope:

- Attacks that need an already compromised user account or administrator access to your computer.
- What an app's own uninstaller does. SpiderCleaner starts the system's method and checks the result. It does not
  control what the uninstaller of another vendor removes.
- Files that stay behind because SpiderCleaner could not prove whose they are. That is the intended behaviour,
  see [How SpiderCleaner decides](docs/safety.md).
- Problems in third-party dependencies that do not affect SpiderCleaner. If they do, a report here is welcome; please
  also report them upstream.

## Running SpiderCleaner safely

- **Download it only from the [releases page](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases).** Each release
  has a file `SHA256SUMS.txt` with a SHA-256 checksum for every file.
- **Keep automatic updates on.** An update is installed only if it carries the project's update signature.
- **The macOS app is signed with a Developer ID and notarized by Apple.** It has fewer automatic tests than the
  other two, and one test by hand on a Mac in daily use: the [README](README.md#quick-start) says what was
  shown and what was not.
- **The Windows installer is not code signed,** so Windows shows a SmartScreen warning on a first install ("More
  info", then "Run anyway"). Compare the checksum if you want to be sure.
- **Read the review before you confirm.** Only caches that were verified are preselected. Settings and data are
  your choice.
- **Keep the recovery folder until you are sure.** "Delete for good" is the only step that cannot be undone.
- **Building from source:** a development build cannot act on real apps or folders, and works on test data only. Do
  not try to change that to test on your own apps.
