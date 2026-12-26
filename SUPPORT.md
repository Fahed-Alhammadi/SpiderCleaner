# Getting help

SpiderCleaner is made by one person. A question with the right details gets a good answer much sooner.

> **Status:** an early release (0.2.x). The download is on the
> [releases page](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest), and the
> [README](README.md#quick-start) says which file is for which system. On macOS the released app was tested by hand
> on one Mac in daily use: [Features and limits](docs/features.md) says what was tested where.

## Look here first

| What you see | Try this |
| --- | --- |
| I cannot find the download | It is on the [releases page](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest), under "Assets": the `.dmg` for macOS, the `-setup.exe` for Windows, the `.deb` or the `.AppImage` for Linux. The files `latest.json`, `.app.tar.gz` and `SHA256SUMS.txt` are for updates and for checking a download. |
| Windows: "Windows protected your PC" when I start the installer | The installer is not code signed, so SmartScreen shows on a first install. Choose "More info", then "Run anyway". To be sure the file is the project's, compare it with `SHA256SUMS.txt` of the release. |
| Linux: the AppImage does not start | Make it executable first: `chmod +x SpiderCleaner_X.Y.Z_amd64.AppImage`. If it says that FUSE is missing, start it with `APPIMAGE_EXTRACT_AND_RUN=1` in front. |
| macOS: something looks wrong after an uninstall | Stop, and do not empty the Trash: the application is there. The released app was tested by hand on one Mac only, so your Mac may show something new. Please [open an issue](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues/new/choose) and say what you saw, with the macOS version. |
| The window says "Sample data" on every screen | You run a development build. Its applications are made up and live in a test folder below the build's own data folder. Nothing on your computer is read or changed. Settings has "Reset sample data" to start again. |
| The window says "Not available in this build" | Only a release build under the released identifier may work on a real computer. This build is neither that nor a development build, so it lists nothing and changes nothing. Settings and About still work. |
| The window says "SpiderCleaner could not open its data" | The app works below your home folder. It could not open that folder, or its own data folder does not lie below it. No application was changed, and none of your files was moved away or deleted. |
| The window says "The disk is full" | SpiderCleaner could not open its data because the disk has no free space left. No application was changed, and none of your files was moved away or deleted. Free some space, then quit SpiderCleaner and open it again. |
| An application is in the list and has no "Uninstall" | Open it. The panel says why in a sentence: for example it came from the App Store, a snap, or its uninstall command is not safe to run. [Features and limits](docs/features.md) has the list per system. |
| Leftovers: "Could not be read" | SpiderCleaner could not look into that folder, so it does not know what is there. On macOS the panel explains the permission and opens the system's settings. |
| An item in Recovery shows as changed and cannot be put back | The files in it have new numbers on the disk. That happens after a restore from a backup, or when the home folder was copied to another disk. The files are still in the recovery folder. [How an item is recognised](docs/safety.md#how-an-item-in-the-recovery-folder-is-recognised) says more. |
| The recovery folder holds a file named `reserve` | It is 1 MiB that SpiderCleaner keeps free, so that "Delete for good" still works when the disk is full. Leave it. It comes back if you remove it. |
| Linux: the uninstall failed and the result speaks of a password or a prompt | The system's password prompt did not let the removal through. The result says whether the password was not accepted or the session has no prompt to show. A desktop session has one. A bare terminal session may not. SpiderCleaner then asks dpkg about the package again. If the package is as it was, the result says "Nothing was changed". If it changed meanwhile, the result says what was seen and "Not verified". |
| Windows: a folder is named under Leftovers and cannot be chosen | It lies in `Program Files` or outside the places SpiderCleaner works in, or it is only named like the program. SpiderCleaner never asks for administrator rights and never moves a folder by its name alone. You can remove it yourself. |
| `npm run tauri:dev` stops with a missing library on Linux | Install the packages Tauri needs, see [Building and testing](docs/development.md#what-you-need). |
| `cargo` uses the wrong Rust version | Run `rustup toolchain install` in the project folder. It installs the version named in `rust-toolchain.toml`. |

The [documentation](docs/README.md) has the rest.

## Ask

- **A question or a problem:** [open an issue](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues/new/choose). Look
  through the [existing ones](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues?q=is%3Aissue) first, also the closed
  ones.
- **A security problem:** [report it privately](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories/new).

Please leave out passwords, tokens and personal data. A list of your apps or a path with your user name in it is
personal data too: replace what you do not want to show.

Only the latest release is supported.
