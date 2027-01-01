# Changelog

All notable changes to SpiderCleaner, newest first.

## Unreleased

- **Windows: removing SpiderCleaner no longer leaves a registry key.** Its installer notes its folder and
  language under `HKCU\Software\Fahed Alhammadi\SpiderCleaner`. The uninstaller removed that key only when
  "Delete the application data" was ticked. It goes with every uninstall now. Every version up to 0.2.4 has the
  fault. The key held no data of yours and did nothing. If an older version is already removed, the key can
  be deleted by hand.

## 0.2.4 (2027-01-01)

**Linux: a security fix in a library.**

- **Linux: a known advisory in `zbus` is fixed** (RUSTSEC-2026-0752). A program that offers a service on the
  desktop's message bus can stop answering when it adds or removes objects while it answers a call.
  SpiderCleaner adds its one object at the start and none later, so we know of no way this could happen in
  0.2.3. It has the corrected library now.
- **Linux: a withdrawn library version is replaced** (`field-offset` 0.3.7, now 0.3.8). Its author withdrew it
  for a rule that only matters while a program is built. Nothing changes in how the app runs.
- **macOS and Windows:** nothing changed in the app. The version number is the same on all three systems.
- **The security check of the sources** now also finds library versions that their author withdrew. It was
  meant to do so before, but could not look them up.

## 0.2.3 (2026-12-31)

**Linux: a security fix in two libraries.**

- **Linux: three known advisories in two libraries are fixed** (RUSTSEC-2026-0724 and RUSTSEC-2026-0740 in
  `zbus`, RUSTSEC-2026-0741 in `zvariant`). A program of the same user could cut the app off from the
  desktop's message bus, make it use a lot of memory, or make it stop. Versions up to 0.2.2 have the fault,
  on Linux only. Nothing was read, changed or deleted through it.
- **macOS and Windows:** nothing changed in the app. The version number is the same on all three systems.
- **New before every release:** the finished files are installed over the version before and opened, on
  Ubuntu 24.04 and 26.04, Debian 13, Windows and macOS, and only then published. Settings and data must
  still be there. On Linux a leftover that the old version had moved is restored by the new one, through
  the window.
- **Seen on a real Mac (2026-12-27).** The author's Mac updated itself from 0.2.1 to 0.2.2. The Dock kept
  one icon after "Restart to update", and the applications show their own icons. Both stood as "not seen
  yet" in the notes of 0.2.1 and 0.2.2. One Mac, one person.

## 0.2.2 (2026-12-27)

**On macOS the applications show their own icons.**

- **macOS: the applications show their own icons.** In 0.2.0 and 0.2.1 the list on a Mac showed a letter
  for almost every application. macOS hands the icon of a real application out in another form (16-bit
  floats) than its general picture, and only the general one was read. Both are read now. Found by the
  author on his own Mac with the released 0.2.1. The test on GitHub's Mac used an application without an
  icon of its own, so it passed; it now also makes one that brings its own icon. The corrected reader was
  run over the pictures macOS gives for two real applications. **Not seen yet:** the icons in a real
  window on macOS.
- **macOS: the first update with the new restart.** The update from 0.2.1 to this version is the first one
  that 0.2.1 restarts, so the first one where the Dock should keep one icon. Nobody has seen that yet. If
  the Dock shows a second SpiderCleaner icon after "Restart to update", quit the app, open it again, and
  please report it.
- **Updates seen (2026-12-27).** The released 0.2.0 updated itself to 0.2.1 on Windows 11 and on Ubuntu
  24.04 (`.deb` and AppImage). The author's Mac updated itself to 0.2.1 too, with the second Dock icon
  that the notes of 0.2.1 announced. On that Mac the released 0.2.1 showed sizes, the sort menu and the
  filter in a real window.
- **macOS: no publisher.** Every application on a Mac says "Publisher not known". The app does not read a
  publisher on macOS. That is a gap, not a fault of your Mac.
- **Linux: a known advisory in a library (RUSTSEC-2026-0724, `zbus`).** A program of the same user can cut
  the app off from the desktop's message bus; opening links and the check for a second copy then stop
  working until the app is started again. Nothing is read, changed or deleted by it. There is no fixed
  version to update to yet, so this release still has it, as 0.2.0 and 0.2.1 do. `SECURITY.md` says more.
- Windows and Linux are otherwise unchanged.
- **Tested.** The whole set of tests on the three systems: Linux 1001 and 1023 in a release build,
  Windows 885 and 928, macOS 1000 in a debug build, and the 349 tests of the window. The packages were
  installed, started and removed on Ubuntu 24.04 and 26.04, Debian 13 and Windows 11, and a trial build
  updated itself to a trial 0.2.3 on Linux (`.deb`, AppImage) and Windows. The real tests on Linux and
  Windows ran again.

## 0.2.1 (2026-12-27)

**The list of applications can be sorted and filtered, the details name the day an application was installed, and on macOS the Dock keeps one icon after an update.**

**Before you update (macOS).** The update to this version still shows the fault described below, one last
time: the restart is done by the version you have. If the Dock shows a second SpiderCleaner icon after
"Restart to update", quit the app and open it again. From the update after this one it does not happen.

- **macOS: one icon in the Dock after an update.** After "Restart to update" the Dock showed a second
  SpiderCleaner icon beside the one kept in the Dock, until the app was closed and opened again. The new
  version was started while the old one still ran. Now the old version ends first: a small helper waits until
  it is gone and then opens the new one. If the helper cannot be started, the app restarts as before, so it
  never stays closed. Windows and Linux restart as before. Tested with automatic tests on macOS and Linux.
  **Not seen in a real update yet:** that needs the update after this version, on a Mac.
- **The first update on macOS (2026-12-27).** The author's own Mac updated itself from the released 0.1.0 to
  0.2.0, with the fault above. It was one Mac and one person.
- **The list of applications can be sorted and filtered.** A click on the column head Name or Size sorts by
  it, a second click turns the order around. A Sort menu offers every order: name, size, and the day an
  application was installed or last updated. A new filter "Show" lists only what can be uninstalled, or only
  what is listed and no more. An application whose size or day is not known stands at the end.
- **The details name the day under "Installed or updated".** macOS gives the day the application was put into
  its Applications folder, Windows the day its installer recorded (many record none), Linux the day dpkg last
  wrote the package's files. Flatpaks and snaps show no date. The date is for looking and sorting only.
- **What was tested.** The sorting, the filter and the date in a real window on Linux (Ubuntu 24.04) and on
  Windows 11, with dummy applications. The date itself on a real system on all three: Ubuntu 24.04 and
  26.04, Debian 13, Windows 11, and a Mac hosted by GitHub. **Not seen:** the sorting and the date in a real
  window on macOS.
- **The whole set of tests, on the sources of this version.** Linux: 1000 tests in a debug build and 1022 in
  a release build. Windows: 884 and 927. macOS: 999 in a debug build. The tests of the window: 348 on Linux,
  345 and 3 skipped on Windows. A trial build of the packages was installed, started and removed again on
  Ubuntu 24.04 and 26.04, Debian 13 and Windows 11. With trial builds and a throwaway key, 0.2.1 updated
  itself to a trial 0.2.2 from the `.deb`, the AppImage and the Windows installer.
- **The first real update was watched (2026-12-26, no code changed).** The released 0.1.0 found 0.2.0 by
  itself from GitHub, downloaded it, showed "Restart to update" and was 0.2.0 after one press: on Windows 11
  (the installer) and on Ubuntu 24.04 in a test container (the `.deb` and the AppImage). Not seen: the
  system's password prompt for the `.deb` update, and any update on macOS. The entry of 0.2.0 below is the
  text the released app shows, so it still says that no update had been seen.

## 0.2.0 (2026-12-26)

**Every application shows its own icon and its size, and the details show the data an application keeps.**

- **Every application shows its own icon.** In the list, the details, the result of an uninstall,
  Leftovers, Recovery and History. The confirmation dialogs are the system's own and stay text only.
  - **Where the picture comes from.** macOS: the picture the system shows for the application. Linux: the
    icon the desktop file names, from the usual icon folders (PNG first, then SVG), also for Flatpak
    applications. Snaps show no icon. Windows: the icon the uninstall entry names (`DisplayIcon`),
    otherwise the uninstaller's own file. MSI products that name no icon, and entries that are removed
    through a store command, show no icon.
  - **No icon means a tile with the first letter of the name.** A missing icon never hides or blocks
    anything.
  - **Reading an icon changes nothing on disk and runs nothing from the application.** Icons are kept in
    memory only (at most 512, at most 32 MiB). They are never stored and never sent anywhere. After a
    restart, items of applications that are gone show the letter tile.
  - **Limits.** A PNG has at most 1024 x 1024 pixels and 256 KiB. An SVG has at most 128 KiB and is
    screened: no embedded documents, no scripts, no pictures from outside, and only a few repeated parts.
    A read that does not answer is given up: after 2 seconds before an uninstall, after 10 seconds in the
    window.
  - **Tested.** Linux: in a real window on Ubuntu 24.04 (PNG, SVG, Flatpak, the result page, Leftovers,
    Recovery), and by real tests on Ubuntu 26.04, 24.04 and Debian 13. Windows: in a real window on
    Windows 11 (the list, the details, the result page, Leftovers, Recovery and History), and by real tests.
    macOS: by a real test on a Mac hosted by GitHub (2026-12-26). The system's general icon of a dummy
    application came back as a valid PNG (about 10 kB, in 155 ms), asked from a thread that is not the
    main thread.
  - **Not tested yet.** An application with its own icon file on macOS. The icons in a real window on
    macOS. Dark mode and 200 percent scaling in a real web view.
- **Every application shows its size.** The list has a Size column, and the details show the size too.
  A size that is not known is a dash in the list and "Not known" in the details, never zero. "more
  than ..." means that the size could not be read completely.
  - **Where the size comes from.** macOS: SpiderCleaner adds up the lengths of the files in the
    application bundle. Linux: what the package system records: the `Installed-Size` of a package, and
    Flatpak's own size, which Flatpak rounds. Snaps show no size. Windows: the size the installer
    recorded in the uninstall entry (`EstimatedSize`). It can be missing or rough.
  - **Sizes arrive after the list,** four at a time, so the list never waits for one. They are kept in
    memory only. When the list is read anew, they are asked again.
  - **"Data it keeps", in the details of the opened application.** The folders that carry the
    application's exact identifier, with their sizes. They are looked for in the same places and by the
    same strict name rule as leftovers. For application bundles on macOS and for Flatpak applications
    only. Windows programs, Linux packages, snaps and Homebrew casks get no such line.
  - **"Data it keeps" is information only: nothing can be chosen or moved there.** Choosing and moving
    still happens only after the uninstall, under Leftovers, with every check as before.
  - **On macOS a folder in `~/Library/Containers` is named, but not opened or measured, while the
    application is installed.** Opening it can make macOS ask for access to another application's data.
    The total then says "more than". After the uninstall the search for leftovers measures it as before.
  - **Measuring only reads. It changes nothing on disk.** It produces nothing that a move or a delete
    could use.
  - **Limits.** One walk reads at most 200000 names and goes at most 64 levels deep. Links are never
    followed, and a walk never leaves its volume. Beyond a limit, on another volume or at a closed folder
    the size says "more than". At most four sizes and two measurements of "Data it keeps" run at once.
  - **Tested.** By unit tests and by tests of the whole flow on a made-up system, on macOS, Linux and
    Windows. Linux, by real tests on Ubuntu 26.04, 24.04 and Debian 13: the size of a dummy package equals
    the `Installed-Size` of its control file, and the size of a dummy Flatpak is what Flatpak itself says,
    within its rounding. Windows 11, by real tests: `EstimatedSize` is read, and a value of another type
    is refused. The numbers of "Data it keeps" equal what the search for leftovers reports for the same
    folders after the uninstall (a test of the engine on a made-up system).
  - **Tested in a real window (2026-12-26).** Linux, a release build on Ubuntu 24.04, run twice:
    the Size column shows 43 kB for a dummy package (its `Installed-Size` of 42, times 1024) and the dash
    for packages without the field. The details of a package show the size and no "Data it keeps". The
    details of the dummy Flatpak show "Data it keeps: 30 kB in 1 place" with
    `~/.var/app/org.example.SpiderDummy`. After the uninstall the Leftovers page, the move dialog and
    Recovery report the same 30 kB. Windows 11, the release build on the test machine: 21 rows,
    15 with a size and 6 with the dash, every one equal to the entry's `EstimatedSize` times 1024. Details
    with a size and with "Not known", and no "Data it keeps" for either. The Uninstall button is fully
    visible and can be clicked at 1120 x 760 and at the smallest window. Light and dark, the dark one
    through an emulated colour scheme. The real tests on Windows passed. The test of a closed
    subfolder ran in a session without administrator rights and passed. The second-volume script passed.
  - **The whole set of tests, on the sources of this version.** Linux: 988 tests in a debug build and
    1010 in a release build. Windows: 880 and 923. The tests of the window: 330 on Linux, 327 and 3 skipped
    on Windows. A trial build of the packages was installed, started and removed again on Ubuntu 24.04
    and 26.04, Debian 13 and Windows 11.
  - **Tested on a Mac hosted by GitHub (2026-12-26).** The walk through an application bundle, by a real
    test: a dummy application of 460 bytes was measured completely, and reading it changed nothing.
  - **Not tested yet.** A large application bundle on macOS, and the sizes in a real window on macOS.
    Whether macOS asks for access when only the names in `~/Library/Containers` are listed. A "more than" size and a "not measured" folder in a real window:
    the dummies do not produce them. How accurate the sizes are that installers record. 200 percent
    scaling in a real web view. The window run on Ubuntu 26.04 and Debian.
- **Version 0.1.0 was tested by hand on a Mac in daily use** (2026-12-25 and 26, by the author, on his own
  Mac, with the dmg from the release page and applications he chose). Gatekeeper accepted the app and it
  started. An application was uninstalled and lay in the Trash, and "Put Back" returned it. Leftovers were
  moved to the recovery folder, "Restore" put one back, and "Delete for good" removed three items. The
  reload keys did not load the window again. Not seen on macOS: the refusal when the App Management
  permission is missing (macOS refused nothing in this test), Full Disk Access, an update on macOS, a full
  disk and VoiceOver. It was one Mac and one person. The entry of 0.1.0 below is the text the released app
  shows, so it still says what was known on the day of the release. Version 0.2.0 itself has not been
  tested by hand on a Mac yet.
- **A correction to the entry of 0.1.0.** It says that the full disk was tested "on Linux only, and not for
  an uninstall". Later on the day of that release, five uninstalls ran on a full disk on Linux, and the
  same tests of the engine ran by hand on a small volume on Windows. Not tested: a full disk on macOS.
- **This is the first version an installed app can update to.** An update from a published release, with
  the project's key, has not been seen before this release, and no update has been seen on macOS at all.
  If the app does not offer 0.2.0 by itself, download it from the release page and install it over 0.1.0.

## 0.1.0 (2026-12-25)

**The first version: uninstall an application with the system's own method, see what it left behind, and move
what you choose into a recovery folder that you can restore from.**

- One list of the applications on your computer, with version, source and the reason when one cannot be
  uninstalled.
- An uninstall always goes through the system's own way, after you confirmed it in a dialog of the system.
  Afterwards SpiderCleaner asks the system again and says "Verified removed" only when the application is gone.
- Leftovers are shown with the reason for each. Only verified caches start chosen. What you choose is moved into
  a recovery folder, not deleted. Restore puts it back. Deleting for good is a separate step.
- A history of every job with its outcome, also the ones that failed. When the window was loaded again
  while a job ran, a notice names the job and how it ended.
- Deleting for good also works when the disk is full. SpiderCleaner keeps a file of 1 MiB named `reserve` in
  its recovery folder and gives that room back when a delete or an uninstall needs it. An uninstall keeps
  it until it is needed, so that a disk that fills up while the uninstaller runs does not keep
  SpiderCleaner from writing down that the application is gone. When the app cannot
  open its data because the disk is full, the window says "The disk is full" and what to do.
- When an uninstall fails, the result shows what the uninstaller printed, with its own lines.
- Light and dark appearance, and updates that are checked against the project's signature. The app never
  restarts by itself. An update check that gets no answer ends after 30 seconds, and a download that stands
  still after a minute. Then "Check now" is offered again.
- The window can be used at its smallest size and at 200 percent zoom.
- No account, no advertising, no telemetry.

What each system does:

- **macOS 15 or later:** an application that belongs to you is moved to the Trash by the system. App Store
  applications, installer packages, Homebrew casks and applications of the system are listed only. Leftovers
  are looked for in eight places of your Library folder, by the exact identifier, and none can be chosen
  while macOS knows a second copy of the application or cannot be asked. A missing permission is explained
  where it showed, with a button that opens the system's settings.
- **Linux (Ubuntu 26.04 and 24.04, Debian 13):** a Debian package is removed through the system's password
  prompt, and only when nothing else would be removed with it. A Flatpak of your user is removed without a
  password. Snaps and Flatpaks for all users are listed only, and so are the packages a desktop session is
  made of (GNOME, KDE Plasma, Xfce and others, the login screens, the display servers). The data folder of a
  Flatpak is the place looked at for leftovers. When the password prompt refuses, the result says whether the
  password was not accepted or the session has no prompt to show. After a prompt that was closed or
  refused, SpiderCleaner asks dpkg about the package again. Only when the package is as it was (the same
  status letters and the same version) does the result say that nothing was changed. When dpkg refuses a removal, the result
  says that the package is still installed and that dpkg keeps a note about it.
- **Windows 11:** the program's own uninstaller runs, with its own windows, or Windows Installer for an MSI
  product. For an MSI product SpiderCleaner asks Windows Installer for whom it is installed: a product of
  your user alone is shown as "This user" and gets no hint about administrator rights (unless an
  administrator's policy installed it for you), and a product of
  another user of the computer is listed with the reason and cannot be uninstalled from your account. Apps
  from the Microsoft Store are not listed. The install folder a program left behind in
  `AppData\Local\Programs` can be moved to the recovery folder, when the program's own uninstaller lay in it,
  no installed program has anything in it and no program is running from it. Folders that are only named like
  the program are shown and cannot be chosen. A folder in `Program Files` is named and never touched. So is
  a folder on another drive. A folder that another drive is mounted in, or that holds such a folder, is
  shown and never moved.

Known limits:

- **macOS is the least tested of the three systems.** The part that asks macOS ran for the first time on
  2026-12-25, on a test Mac hosted by GitHub, with dummy applications. The system moved them to the Trash
  with their content, from `~/Applications` and from `/Applications`. macOS answered the question about a
  second copy: yes while one existed, no after it was removed. A dummy that was running was refused and not
  closed. Not shown yet: the refusal when the App Management permission is missing, Full Disk Access, "Put
  Back" in the Trash, and the packaged app on a Mac in daily use. The author tests that by hand after this
  release.
- On Linux the removal ran through the real `pkexec` and polkit in test containers of all three systems,
  with the action file the package ships. A rule of the test container answered in place of a person. Not
  seen by a person yet: the password dialog of a desktop, and a
  prompt for administrator rights on Windows.
- Snaps are read by rules that were tested against recorded output of snap 2.78. The app itself has not
  run on a system with snaps.
- Items in the recovery folder stay usable after a restart that gives the disk another number. After a
  restore from a backup, or a move of your home folder to another disk by copying, they show as changed:
  they cannot be put back from the app, only deleted for good. The files are still in the recovery folder.
- The full disk was tested on Linux only, and not for an uninstall. On a full disk the window does not try
  again by itself: free some space, quit SpiderCleaner and open it again.
- One MSI product was uninstalled on a real Windows: a dummy product made for the test, installed for the
  current user, with the test answering the question of Windows Installer. The test also checks that the
  product is shown as "This user". The same was done once through the app's window. Not run: an MSI product for all users (it needs the prompt for
  administrator rights), a vendor's real MSI product, and an MSI product that a second user of the same
  computer installed (the test machine has one account; an entry that Windows Installer does not know was
  used in its place).
- When Windows Installer does not answer, or has a product both for all users and for your user, the product
  is shown as "All users" with the hint about administrator rights, as its entry in the list says.
- A home folder on a network drive is not supported on Windows.
- The Windows installer is not code signed, so Windows shows a SmartScreen warning on a first install.
  Choose "More info", then "Run anyway".
- Leftovers can be looked for only until SpiderCleaner is closed after the uninstall.
- Updates were tried with trial builds on Linux (`.deb` and AppImage) and on Windows: version 0.1.0 updated
  itself to 0.1.1, with a throwaway key and a feed on the test machine. Not tried yet: an update from a
  published release with the project's key, and any update on macOS.
