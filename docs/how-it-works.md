# How it works

> **Status:** the steps below are built. A development build runs them with **sample data**: made-up applications
> in a test folder, with a stand-in for the system's uninstaller. A release build runs them on the computer it
> is on. That was tested with dummy applications on Linux and on Windows. The part for macOS ran on a test
> Mac hosted by GitHub, with dummy applications, and the released 0.1.0 was tested by hand on one Mac in daily use.
> [Features and limits](features.md) has the table per system.

## One uninstall, step by step

```mermaid
flowchart TD
    a["1. Choose an app"] --> b["2. Note what belongs to it"]
    b --> c["3. The system uninstalls it"]
    c --> d{"4. Is it really gone?"}
    d -- "no, or not sure" --> stop["Stop. Nothing else is touched."]
    d -- "yes" --> e["5. Look for leftovers"]
    e --> f["6. You review the list"]
    f --> g["7. Chosen leftovers move to the recovery folder"]
    g -. "later, if you want" .-> h["Restore, or empty the folder"]
```

1. **Choose an app.** SpiderCleaner lists the apps the system knows about, and says for each one whether it can
   uninstall it.
2. **Note what belongs to it.** Before anything changes, SpiderCleaner writes down the app's exact identifier, for
   example `com.example.notes`, and the places where the system says the app keeps files. This step only reads.
3. **The system uninstalls it.** You confirm it first, in a dialog of the system that the app's native side opens.
   The dialog says what will happen. Then SpiderCleaner starts the system's own uninstall method for this kind of
   app: on macOS the application is moved to the Trash, on Linux the package system or Flatpak removes it, on
   Windows the program's own uninstaller runs. If the system asks for your password, you see the system's own
   question.
4. **Is it really gone?** SpiderCleaner asks the system again. If the app is still listed, or if the answer is not
   clear, it stops here. Leftovers of an app that is still installed are not leftovers.
5. **Look for leftovers.** SpiderCleaner looks in a fixed list of places for entries that carry the app's exact
   identifier. It does not search your whole disk, and it does not look into your documents. A place it could
   not read is named, and is never counted as empty. On Windows folders carry no identifier: there it looks at
   the install folder the program's own entry named, and shows folders that are named like the program without
   offering them.
6. **You review the list.** Every entry has a kind and a reason. Only verified caches are preselected.
   [How SpiderCleaner decides](safety.md) has the rules.
7. **Chosen leftovers move to the recovery folder.** Each move is written into a journal first. Right before the move,
   SpiderCleaner checks again that the entry is still the one you reviewed. If something changed, that entry is
   skipped. There is no second way that deletes instead.

Afterwards you can restore items to where they were, or delete them for good. Deleting asks again, because it
cannot be undone. Until then the files still use disk space. Moving, restoring and deleting each get their own
dialog, and the dialog shows what the app itself holds, not what the window sent.

## The parts of the program

| Part | Folder | What it does |
| --- | --- | --- |
| Core | `crates/core` | The rules: identifiers, the kinds of leftovers, plans, the safety gate. Plain Rust with no interface, so that it can be tested alone. |
| Engine | `crates/engine` and the crates below it | The flows: uninstall, check, scan, move, restore, delete. With the journal, the recovery folder and the index. |
| System | `crates/platform`, `crates/adapter-macos`, `crates/adapter-linux`, `crates/adapter-windows` | What the engine asks a system, a made-up system in a test folder, and one adapter for each real system. Each adapter is rules that are tested with made-up answers, and a small part that really asks the system. |
| App | `desktop/src-tauri` | The Tauri program. It runs the engine, keeps the plans, and asks you in a native dialog before anything changes. |
| Interface | `desktop/src` | What you see, written in React and TypeScript. It shows lists and asks for decisions. It cannot run commands or name paths by itself. |

The interface runs in the system's web view and is treated as the less trusted side. It can only ask the app for a
small set of named actions, and it sends IDs, never paths. A step that removes or moves something gets its
confirmation from the app's native side: the window cannot say that you agreed.

## Development builds and real builds

SpiderCleaner removes things, so a build made for development must not be able to reach real apps. In a
development build only a test stand-in exists, with made-up apps in a test folder below the build's own data
folder. The parts that really ask a system are not compiled into such a build at all. The decision is made when
the program is compiled and cannot be switched off. Only a release build under the released identifier works on
the real system, and it never shows sample apps. See
[Development builds cannot touch real apps](safety.md#development-builds-cannot-touch-real-apps).

## What it contacts

- **GitHub, to look for an update.** The released app reads one small file from the project's latest release and,
  if there is a newer version, download it from there.
- **Nothing else.** No account, no telemetry, no advertising. The list of your apps and the paths on your computer
  never leave it.

A development build contacts nothing: its update check is switched off.

## Where things are kept

The recovery folder, the journal and the history are kept in the app's own data folder for your user, on your
computer: `~/Library/Application Support/io.spidercleaner.desktop/data` on macOS,
`~/.local/share/io.spidercleaner.desktop/data` on Linux and `%LOCALAPPDATA%\io.spidercleaner.desktop\data` on
Windows. A development build uses a different data folder than the released app, so the two never mix. The
two settings (appearance, automatic updates) are in a small file in the app's settings folder.

The recovery folder also holds a file named `reserve` of 1 MiB. It only keeps room, so that deleting for good
still works when the disk is full: [A full disk](safety.md#a-full-disk).
