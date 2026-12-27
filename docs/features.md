# Features and limits

> **Status:** an early release (0.2.x) for macOS, Linux and Windows. The download is on the
> [releases page](https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest). The table below says for
> each system what it lists, what it can uninstall, and what was really tested and where. **On macOS the
> released app was tested by hand on one Mac in daily use, next to the automatic tests on a hosted test Mac.**
> A development build works only on **sample data**: made-up applications in a test folder. Only a release build under the released identifier works on the computer it runs on.

Three words are used with care on this page:

- **Tested on a real system** means: a release build ran on that system and did it, with dummy applications that
  the test installed itself. The place is named. A test by hand, with the released app and applications a
  person chose, is called that.
- **Tested with made-up systems** means: the rules ran against scripted answers and made-up folders. That proves
  the decisions, not that the system answers as expected.
- **Not run** means: written and compiled, never executed.

## What each system can do

| | macOS 15 or later | Linux (Ubuntu 26.04, 24.04, Debian 13) | Windows 11 |
| --- | --- | --- | --- |
| **Listed** | Applications in `/Applications` and `~/Applications`, and one folder level below them | Debian packages that have an entry in the application menu, Flatpak applications, snaps | Programs with an entry in the list of installed programs, for all users and for this user |
| **Can be uninstalled** | An application that belongs to you, is not from the App Store, was not put there by an installer package or by Homebrew, holds no system extension, and is not running. It is moved to the Trash by the system. | A Debian package whose removal takes nothing else along: apt is asked first, then `dpkg --remove` (or `--purge`) for that one package runs through the system's password prompt. A Flatpak of your own user: no password. | A program whose own uninstaller can be started safely, and Windows Installer (MSI) products by the product code of their own entry. The uninstaller's own windows run. |
| **Listed only, with the reason** | App Store applications, applications of the system or of another user, package-installed ones, Homebrew casks, applications with a system extension, duplicates, running applications | Snaps, Flatpaks for all users, packages the system needs, the packages a desktop session is made of, packages on hold, packages whose removal would take others along | Entries without an uninstaller, entries whose command is not safe to run, entries that point to the product code of another entry, duplicates, and every entry of your own user while SpiderCleaner runs with administrator rights |
| **Not listed** | iOS applications on a Mac | Packages without an entry in the application menu | Apps from the Microsoft Store (MSIX), system components, updates |
| **Leftovers that can be moved** | Eight places in `~/Library`, by the exact identifier. A place that cannot be read is named. Not offered while macOS knows a second copy of the application somewhere else, or cannot be asked. | `~/.var/app/<id>` of a Flatpak | The install folder a program left behind in `AppData\Local\Programs` of your profile, when its own entry named that folder, its uninstaller lay in it and no installed program has anything in it. Never chosen for you. |
| **Leftovers that are only shown** | Entries with a similar name, and anything another application may own | The same | A folder in `AppData\Roaming` or `AppData\Local` that is named like the program or its publisher. A folder in `Program Files` or in another place is named with the reason and never touched. |
| **Tested on a real system** | **Yes: on a test Mac hosted by GitHub, and once by hand on a Mac in daily use.** On 2026-12-25 the part that talks to macOS ran there for the first time, with dummy applications. The system moved them to the Trash with their content, from `~/Applications` and from `/Applications`. macOS answered whether it knows a second copy: yes while one existed, no after it was removed. A dummy that was running was refused and not closed. On 2026-12-25 and 26 the author tested the released 0.1.0 by hand on his own Mac in daily use, with the dmg downloaded in a browser and with applications he chose: Gatekeeper accepted the app and it started, an application was uninstalled and lay in the Trash, "Put Back" returned it, leftovers were moved to the recovery folder, "Restore" put one back, and "Delete for good" removed three items. It was one Mac and one person, not a series of tests. Not seen: the refusal for a missing App Management permission (macOS refused nothing in that test), Full Disk Access, a full disk and VoiceOver. An update was seen later, once (2026-12-27). The list he used: [Testing on a Mac](testing-on-macos.md). | **Yes**, in throwaway containers of all three systems, with dummy packages and a dummy Flatpak, also through the app and its window. The removal of a package ran through the real `pkexec` and polkit there, with the rule file the package ships: allowed, refused, no prompt to show, and a prompt that was cancelled. A typed password was tried with polkit's prompt for a terminal, on Debian 13 and Ubuntu 24.04. Not seen: the password dialog of a desktop, a typed password on Ubuntu 26.04, and a system with snaps. The list of snaps is read by rules that were tested against recorded output of snap 2.78 from Ubuntu 24.04 and 26.04. | **Yes**, on a Windows 11 test machine, with dummy programs and one real NSIS installer, with and without administrator rights, also through the app and its window: uninstall, the leftover, the move into the recovery folder and the restore. One Windows Installer (MSI) product was removed as well: a dummy made for the test, installed for the current user. Not seen: a prompt for administrator rights (so no MSI product for all users), a vendor's real MSI, and a second drive. |

Never offered on any system: SpiderCleaner itself, the web view it runs on, parts of the system and security
products. The lists that name such products are best effort and will miss some. The other barriers do not depend
on a list: who owns an application and whether it holds a system extension on macOS, what dpkg and apt say about
a package, how Windows marks an entry.

**On macOS only two folders are read.** The list shows `/Applications`, `~/Applications` and one folder level
below them. A copy of an application on the Desktop, in Downloads, deeper down or on another disk is not listed.
Before leftovers can be chosen, SpiderCleaner asks macOS whether it knows the application anywhere else, and
offers none if it does. A copy that macOS itself has never seen is not found that way.

## The list of apps

- One list with search, a filter by source, and a filter "Show": all applications, only those that can be
  uninstalled, or only those that are listed and no more.
- The list starts by name. A click on the column head Name or Size sorts by it, and a second click turns the
  order around. The Sort menu offers the same orders, and the install date too. The order holds until the
  window is closed.
- An application whose size or date is not known stands at the end, in both directions. "More than 2 GB" is
  sorted as 2 GB.
- For each application its icon, its size, its version, where it came from, and a short reason when it cannot be
  uninstalled.
- Open an application to see the whole reason in a sentence, where it is installed, and what an uninstall will
  do on this system.
- When a part of the system could not be read, the screen says that the list may be incomplete. Then no removal
  is called verified.

### The install date

The details name a day under "Installed or updated". No system keeps a clean install date for every
application, so the label says both:

- **macOS:** the day the application was put into its Applications folder (Finder's "Date Added"). An update
  that replaces the application sets it anew.
- **Windows:** the day the installer wrote into the list of installed programs, when it wrote one in the usual
  form. Many installers write none. Some write it again with every update.
- **Linux:** for a package, the day dpkg last wrote the package's files, which is the install or the last
  update. Flatpaks and snaps show no date in this version.

A day that cannot be read is shown as "Not known". The date is for looking and sorting only. Nothing is
offered, chosen or decided by it.

### Icons

Every application shows its own icon: in the list, the details, the result of an uninstall, Leftovers,
Recovery and History. The confirmation dialogs are the system's own and stay text only.

| System | Where the picture comes from | No icon |
| --- | --- | --- |
| macOS | The picture the system shows for the application. | |
| Linux | The icon the desktop file names, from the usual icon folders: PNG first, then SVG. Also for Flatpak applications. | Snaps |
| Windows | The icon the uninstall entry names (`DisplayIcon`), otherwise the uninstaller's own file. | MSI products that name no icon, and entries that are removed through a store command |

- **No icon means a tile with the first letter of the name.** A missing icon never hides or blocks anything.
- **Reading an icon changes nothing on disk and runs nothing from the application.**
- **Icons are kept in memory only:** at most 512, at most 32 MiB. They are never stored and never sent
  anywhere. After a restart, items of applications that are gone show the letter tile.
- **Limits.** A PNG has at most 1024 x 1024 pixels and 256 KiB. An SVG has at most 128 KiB and is screened
  ([how](safety.md#icons-are-only-read)). A read that does not answer is given up: after 2 seconds before
  an uninstall, after 10 seconds in the window.
- **Tested.** Linux: in a real window on Ubuntu 24.04 (PNG, SVG, Flatpak, the result page, Leftovers,
  Recovery), and by real tests on Ubuntu 26.04, 24.04 and Debian 13. Windows: in a real window on Windows 11
  (the list and the details), and by real tests. macOS: by a real test on a Mac hosted by GitHub
  (2026-12-26). The system's general icon of a dummy application came back as a valid PNG (about 10 kB, in
  155 ms), asked from a thread that is not the main thread.
- **A fault found on a real Mac (2026-12-27).** The released 0.2.0 and 0.2.1 showed a letter for every
  application with its own icon file on macOS: the system hands such an icon out in another form than its
  general one. 0.2.2 reads both, and the real test now makes a dummy with its own icon.
- **Seen on a real Mac (2026-12-27).** The author's Mac showed the icons of its applications in the
  released 0.2.2: one Mac, one person.
- **Not tested yet.** Dark mode and 200 percent scaling in a real web view.

### Sizes

The list has a Size column, and the details of an application show its size too. A size that is not known
is a dash in the list and "Not known" in the details, never zero. "more than ..." means that the size could
not be read completely.

| System | Where the size comes from | No size |
| --- | --- | --- |
| macOS | SpiderCleaner adds up the lengths of the files in the application bundle. Links are not followed, and the walk stays on the bundle's volume. | |
| Linux | What the package system records: the `Installed-Size` of a package, and Flatpak's own size, which Flatpak rounds. | Snaps, a package that names no size |
| Windows | The size the installer recorded in the uninstall entry (`EstimatedSize`). It can be missing or rough. | An entry without the value, and entries that are removed through a store command |

- **Sizes arrive after the list,** four at a time, so the list never waits for one. They are kept in memory
  only. When the list is read anew, they are asked again.
- **"Data it keeps", in the details of the opened application:** the folders that carry the application's
  exact identifier, with their sizes. They are looked for in the same places and by the same strict name rule
  as leftovers ([the exact-identifier rule](safety.md#the-exact-identifier-rule)). For application bundles on
  macOS and for Flatpak applications only. Windows programs, Linux packages, snaps and Homebrew casks get no
  such line.
- **"Data it keeps" is information only: nothing can be chosen or moved there.** Choosing and moving still
  happens only after the uninstall, under Leftovers, with every check as before.
- **On macOS a folder in `~/Library/Containers` is named, but not opened or measured, while the application
  is installed.** Opening it can make macOS ask for access to another application's data. The total then
  says "more than". After the uninstall the search for leftovers measures it as before.
- **Measuring only reads. It changes nothing on disk** ([how](safety.md#sizes-are-only-read)).
- **Limits.** One walk reads at most 200000 names and goes at most 64 levels deep. Links are never followed,
  and a walk never leaves its volume. Beyond a limit, on another volume or at a closed folder the size says
  "more than". At most four sizes and two measurements of "Data it keeps" run at once.
- **Tested.** By unit tests and by tests of the whole flow on a made-up system, on macOS, Linux and Windows.
  Linux, by real tests on Ubuntu 26.04, 24.04 and Debian 13: the size of a dummy package equals the
  `Installed-Size` of its control file, and the size of a dummy Flatpak is what Flatpak itself says, within
  its rounding. Windows 11, by real tests: `EstimatedSize` is read, and a value of another type is refused.
  The numbers of "Data it keeps" equal what the search for leftovers reports for the same folders after the
  uninstall (a test of the engine on a made-up system).
- **Tested in a real window (2026-12-26).** Linux, a release build on Ubuntu 24.04, run twice: the
  Size column shows 43 kB for a dummy package (its `Installed-Size` of 42, times 1024) and the dash for
  packages without the field. The details of a package show the size and no "Data it keeps". The details of
  the dummy Flatpak show "Data it keeps: 30 kB in 1 place" with `~/.var/app/org.example.SpiderDummy`. After
  the uninstall the Leftovers page, the move dialog and Recovery report the same 30 kB. Windows 11, the
  release build on the test machine: 21 rows, 15 with a size and 6 with the dash, every one equal to
  the entry's `EstimatedSize` times 1024. Details with a size and with "Not known", and no "Data it keeps"
  for either. The Uninstall button is fully visible and can be clicked at 1120 x 760 and at the smallest
  window. Light and dark, the dark one through an emulated colour scheme. The real tests on Windows passed. The test of a closed
  subfolder ran in a session without administrator rights and passed. The second-volume script passed.
- **The whole set of tests, on the sources of this version.** Linux: 988 tests in a debug build and
  1010 in a release build. Windows: 880 and 923. The tests of the window: 330 on Linux, 327 and 3 skipped
  on Windows. A trial build of the packages was installed, started and removed again on Ubuntu 24.04
  and 26.04, Debian 13 and Windows 11.
- **Tested on a Mac hosted by GitHub (2026-12-26).** The walk through an application bundle, by a real test:
  a dummy application of 460 bytes was measured completely, and reading it changed nothing.
- **Not tested yet.** A large application bundle on macOS, and the sizes in a real window on macOS. Whether
  macOS asks for access when only the names in `~/Library/Containers` are listed. A "more than" size and a "not measured" folder in a real window: the
  dummies do not produce them. How accurate the sizes are that installers record. 200 percent scaling in a
  real web view. The window run on Ubuntu 26.04 and Debian.

## Uninstalling

- One confirmation in a dialog of the system, opened by the app's native side. It shows the name, version,
  identifier and source that the app itself holds, what will happen (to the Trash, which package is removed,
  that the uninstaller's windows open and which program that is), whether the system will ask for a password,
  and a short number of the plan.
- SpiderCleaner starts the system's own method and nothing else. If that fails, it stops and says so. It does not
  delete an application's files by hand.
- On Linux you can also remove the package's settings for the whole system. Settings in your home folder are not
  touched by that. Packages that only this application needed stay installed.
- On Linux, when the password prompt does not let the removal through, the result says which of three things
  happened: the password was not accepted or you are not an administrator, the session has no prompt to show,
  or the request was refused for another reason. After a prompt that was closed or refused, SpiderCleaner
  asks dpkg about the package again. Only when the package is as it was does the result say "Nothing was
  changed" (or "cancelled" for a closed prompt). The comparison takes dpkg's three status
  letters and the version. If anything of that changed meanwhile, or dpkg cannot be asked,
  the uninstall is shown as failed and "Not verified". When dpkg refuses a removal, the result says that the
  package is still installed and that dpkg keeps a note that its removal was asked for. The note removes
  nothing by itself.
- When an uninstall fails, the result shows what the uninstaller printed, with its own lines, up to 2000
  characters.
- Known limit on Linux: when SpiderCleaner was started from a terminal in a session that has no password
  dialog, the system asks for the password in that terminal, and the window waits. This follows from how
  `pkexec` behaves. It was not tried with the app.
- SpiderCleaner never types or stores a password and never asks for administrator rights itself. On Linux the
  system's own prompt appears. On Windows an uninstaller may ask by itself, and only for a program whose
  entry lies in the list of the machine, which only an administrator can write. If SpiderCleaner itself was
  started with administrator rights, entries of your own user's list are shown and not uninstalled.
- On Windows the list of the machine also holds Windows Installer (MSI) products of one user. SpiderCleaner
  asks Windows Installer for whom such a product is installed. Yours is shown as "This user", and the dialog
  gives no hint about administrator rights (it keeps the hint when an administrator's policy installed the
  product for you). One that Windows Installer does not have for your account
  (another user installed it, or its entry is left over) is shown as "Not this user" with the reason and
  cannot be uninstalled from here. If Windows Installer gives no clear answer, nothing changes: the product
  is shown as "All users".
- A running application is not closed for you. Quit it and try again.
- Afterwards SpiderCleaner asks the system again. Only when the application is gone it says "Verified removed".
  On Windows that means: the entry is gone from the list of installed programs. A folder the program left
  behind is not hidden and not deleted. It is shown under Leftovers. A failed, cancelled or unclear uninstall is
  shown as it is, and no leftovers are offered.
- On macOS, when the system refuses the move, the app says so where it happened, names the usual reason (the
  App Management permission) and the other ones (the application is locked, or your user may not change its
  folder), and has a button that opens the system's settings. It never asks for a permission before it is
  needed.
- Not in this version: several applications in one go. One at a time, each with its own review.

## Reviewing leftovers

- After a verified removal, a list of what the application left behind, in four groups: caches and logs,
  settings and data, uncertain, protected.
- Every entry says why SpiderCleaner ties it to the application, or why it cannot be chosen.
- Only verified caches start chosen. Settings and data are never chosen for you. Uncertain and protected entries
  cannot be chosen.
- A place that could not be read is named: "Could not be read". The app then never says that nothing was left.
  On macOS this is the data of other apps in `~/Library/Containers` without Full Disk Access.
- On macOS no leftover can be chosen while the system knows a second copy of the application in another place,
  or while the system cannot be asked.
- On Windows a program has no identifier that folders are named after. There the one thing that can be chosen
  is the install folder the program's own entry named, below `AppData\Local\Programs` of your profile, and only
  when the program's uninstaller lay in that folder and no installed program names that folder, one inside it,
  one around it or a file in it. It is not moved while a program is running from it. A folder that is only named
  like the program is shown as uncertain. A folder in `Program Files` that stayed is named, with the reason
  that changing it needs administrator rights. SpiderCleaner never asks for them.
- Known limit: leftovers can be looked for only until the app is closed after the uninstall. The proof of the
  removal is kept in memory and nowhere else.
- Known limit: only places named exactly after the application's identifier are looked at. An application that
  keeps its files under its display name leaves them behind.
- Known limit on Windows: a program whose entry names no install folder, one whose uninstaller lies outside
  its folder and a Windows Installer (MSI) product have nothing that can be chosen, and nothing in the registry
  is looked at. A home folder on a network drive is not supported.

[How SpiderCleaner decides](safety.md) explains the rules behind this list.

## The recovery folder

- Chosen leftovers are moved into a recovery folder. They are not deleted.
- Each move is written down first, so that an interrupted move is sorted out at the next start.
- Restore puts an item back where it was. Something that is there is never replaced.
- Deleting for good is a separate step with its own dialog. It is the only step that cannot be undone. An item
  whose content changed while it lay in the recovery folder is not deleted with the others.
- An item with folders that are read-only or closed is deleted too. If something in an item cannot be deleted
  for another reason (a file of another owner, a file locked against changes), the delete stops there. A part
  of the item may be gone by then, and the item is marked "Needs attention".
- Deleting for good works on a full disk. The recovery folder holds a file of 1 MiB named `reserve` that only
  keeps room. SpiderCleaner gives that room back before a delete, and when it starts
  on a full disk, and writes the file again when there is room. An uninstall keeps the room until one of
  its records finds the disk full, so that it can still write down that the application is gone when the
  disk filled up while the uninstaller ran. A move into the recovery folder frees
  nothing, so it never uses the reserve and answers that the disk is full.
- When SpiderCleaner cannot open its data because the disk is full, the window says "The disk is full" and
  what to do: free some space, then quit SpiderCleaner and open it again. No application was changed, and
  none of your files was moved away or deleted. The window does not try again by itself.
- A second SpiderCleaner that is started on a full disk while the first runs a job leaves the `reserve`
  file to the first.
- Items stay usable when the system gives the disk another number after a restart, as encrypted and
  logical volumes do.
- Known limit: after a restore from a backup, or a move of your home folder to another disk by copying, every
  file has a new number. The items then show as changed. They cannot be put back from the app, only deleted
  for good as changed content. The files themselves are still in the recovery folder.
- One "Delete for good" takes at most 12 items, so that its dialog names every one of them.
- A history of all jobs with the outcome of each step.
- The recovery folder is on the volume of your home folder. A leftover on another volume is shown and cannot be
  moved. So is a folder that another volume is mounted in, and a folder that holds one.
- Disk space becomes free only when an item is deleted for good.

Tested with made-up systems on macOS, Linux and Windows. Tested on a real Linux with the data folder of a dummy
Flatpak, and on a real Windows with the install folder of a dummy program. On a real Mac only by hand: the run
on the hosted Mac moved applications to the Trash and moved no leftovers, and the author's test of the released
0.1.0 on his own Mac moved leftovers, restored one and deleted three items for good. The second
drive of a Windows computer was tested with a virtual disk on the test machine: nothing is moved to it, from
it or together with it, and a delete stops at it.
The full disk was tested on Linux, on a volume of 6 MB without a free byte: start, plan and delete for good,
an uninstall, and a start that cannot open its data. On Windows the same ran by hand on a small NTFS volume.
Not tested: a full disk on macOS. The disk with another number
was tested on Linux by mounting one volume through two devices.

## The app itself

- Light and dark appearance, or the system's. The screens can be used with the keyboard.
- The window is at least 880 by 600. At that size and at 200 percent zoom the page does not scroll as a whole,
  every button can be reached and no text is cut. Below 720 points of width the leftovers stand in one column,
  the list of applications leaves out version and source (the panel of an application names both), and the
  tables of Recovery and History scroll sideways. This was measured in a Chromium browser with the sample
  backend, not in the web view of each system. Larger letters alone, without zoom, are not supported. A screen
  reader was never listened to. The interface is in English only.
- When the window is loaded again while a job runs, the job goes on. A notice then names the job and how it
  ended, or points to History when that is not known. The keys that load a page again are taken away from
  the web view. In the released app on macOS they did not load the window again (the author's test by hand).
  In a packaged app on Linux and Windows that was not looked at.
- Settings and About. About shows the version of the running build, what is new and the license text.
- Each step that changes something is confirmed in a dialog of the system. Only a press of the confirming
  button counts as a yes. The dialog was seen in the app on macOS (with sample data), on Linux and on Windows.
  For an uninstall and a delete the Return key does not confirm: seen on macOS, tested on Linux, and typed
  into the dialogs of the running app on Windows.
- Updates through the built-in updater, checked against the project's update signature. A switch in Settings
  turns automatic updates off. The app never restarts by itself. A development build never checks. A check
  that gets no answer ends after 30 seconds, a download after a minute without a byte, or after two hours in
  all. Then the step counts as failed and "Check now" is offered again. There is no button that cancels a
  download.
- Updates were tried with trial builds: version 0.1.0 updated itself to 0.1.1 from a `.deb`, an AppImage and
  the Windows installer, with a throwaway key and a feed on the test machine. After the time limits were
  added, the trial was run again on Windows only.
- **The first real update (2026-12-26).** The released 0.1.0 found 0.2.0 by itself from GitHub about 30
  seconds after its start, downloaded it, showed "Version 0.2.0 is ready" and waited. After one press of
  "Restart to update" it was 0.2.0 and running again: on Windows 11 (the installer), and on Ubuntu 24.04 in
  a test container (the `.deb` and the AppImage). The downloaded files had the checksums of the release.
  Not seen: the system's password prompt for the `.deb` update (a stand-in answered for it), and any update
  on macOS. After the restart Settings shows the time of the old version's check until the next check.
- **The first update on macOS (2026-12-27).** The author's own Mac updated itself from the released 0.1.0
  to 0.2.0. It was one Mac and one person. After the restart the Dock showed a second icon beside the one
  kept in the Dock, until the app was closed and opened again: 0.2.0 and older start the new version while
  the old one still runs. Later versions end first and are then opened by a small helper that waits for
  that. This is tested by automatic tests, and the author saw it on that Mac on the same day: the update from
  0.2.1 to 0.2.2 left one icon in the Dock. (The update to 0.2.1 itself still showed two, because the old
  version did that restart.)
- No account, no advertising, no telemetry. This is a rule of the project, not a setting.

## What this version does not do

- **No uninstall for applications owned by the system administrator (root), App Store applications, installer
  packages and Homebrew casks on macOS.** They are listed with the reason.
- **No snaps and no Flatpaks for all users on Linux.** Listed only.
- **No Microsoft Store apps on Windows.** Not listed.
- **On Windows, no leftovers beyond the install folder.** Folders that are only named like the program are
  shown and cannot be moved. Nothing in `Program Files` is touched.
- **No registry cleaning.** SpiderCleaner will not search the Windows registry for entries that look unused.
- **No forced removal.** If the system's own uninstall fails, SpiderCleaner stops and tells you.
- **No guessing by name.** A folder that only has a similar name is not treated as a leftover.
- **No bringing back an uninstalled app.** Restore returns leftovers from the recovery folder. On macOS the
  application itself is in the Trash until you empty it. Elsewhere, install it again.
- **No signed Windows installer.** Windows shows a SmartScreen warning on a first install: choose "More info",
  then "Run anyway". Each release lists checksums in `SHA256SUMS.txt`.
- **No extras.** No memory booster, no duplicate finder, no secure erase, no driver cleaning, no startup manager.

## What is still open after the first release

- The checks of this project run on GitHub on every push that changes code, on Linux, macOS and Windows.
  A push that changes only texts runs the quick checks only. On GitHub the macOS part ran for the first
  time on 2026-12-25, on a GitHub-hosted Mac with dummy applications (the table at the top says what it
  showed).
- The author tested macOS by hand on his own Mac in daily use on 2026-12-25 and 26, with the released 0.1.0
  ([Testing on a Mac](testing-on-macos.md) is the list). The uninstall, "Put Back", the move of leftovers,
  "Restore" and "Delete for good" worked. Still not seen on macOS: an uninstall without the App Management
  permission, a look for leftovers without Full Disk Access, a full disk and VoiceOver. One test
  by hand on one Mac is not what the automatic tests on Linux and Windows are.
- The icons of applications on macOS are read by a real test on a GitHub-hosted Mac, with dummy
  applications. In a real window on macOS they were missing in 0.2.0 and 0.2.1; the author saw the
  corrected ones of 0.2.2 on his own Mac ([Icons](#icons) says what was tested).
- The sizes of applications on macOS have not been measured on a real system yet. In a real window sizes were
  seen on Linux and Windows only, and never a "more than" size or a "not measured" folder
  ([Sizes](#sizes) says what was tested).
- The password dialog of a Linux desktop and a prompt for administrator rights on Windows have not been seen
  by a person.
- An update on macOS was seen once, on the author's Mac (0.1.0 to 0.2.0, 2026-12-27). The restart with one
  icon in the Dock has not been seen in a real update. On Windows and Linux the update from 0.1.0 to 0.2.0
  was watched (see above).

## Later, maybe

- A command line tool, `spidercleaner`, for listing apps and showing a plan.
- More kinds of applications on each system, and more places for leftovers on Windows.
- Rules for single apps that keep their files in unusual places.

None of these has a date.
