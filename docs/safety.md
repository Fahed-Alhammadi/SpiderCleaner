# How SpiderCleaner decides

> **Status:** these rules are built into the engine, the app and the parts for macOS, Linux and Windows. On
> Linux and on Windows they ran on a real system with dummy applications. The part for macOS ran on a test
> Mac hosted by GitHub, with dummy applications, and the released 0.1.0 was tested by hand on one Mac in daily
> use. Not seen there: a missing App Management permission and Full Disk Access.

A tool that removes files has to answer one question for every file: does this really belong to the app that was
uninstalled, and to nothing else? SpiderCleaner answers with evidence, not with a score. When the evidence is not
enough, the file stays where it is.

## The five rules

1. **The system's own uninstaller goes first.** SpiderCleaner does not delete program files by itself.
2. **Check, then continue.** After the uninstall, SpiderCleaner asks the system again. Only if the app is gone does it
   look for leftovers.
3. **Move, do not delete.** Chosen leftovers go to the recovery folder. If a safe move is not possible, the entry is
   skipped. It is never deleted instead.
4. **Nothing is preselected except verified caches.** Settings and data are yours to choose. Shared and uncertain
   entries cannot be chosen at all.
5. **Restore.** What is in the recovery folder can go back to where it was, until you empty the folder yourself.

## Kinds of evidence

SpiderCleaner sorts what it knows about a file into four kinds.

| Kind | What it means | Examples |
| --- | --- | --- |
| Proof | The system itself, or an exact identifier in a known place, ties the entry to this app. | The system's record of what the app installed. A folder named exactly `com.example.notes` in the caches folder. |
| Support | It fits, but it does not prove ownership. | The entry sits where the app was installed. The publisher's name matches. |
| Guess | It only looks alike. | A similar name. The same vendor. A date close to the install. |
| Against | Something says the entry may belong elsewhere, or is not safe to move. | Another installed app uses it. It is in a shared or protected place. It is a link that leads somewhere else. It holds personal files. |

Three things follow from this:

- **Proof is needed before anything can be chosen.** Support alone is shown, with its reason, but cannot be chosen.
- **A guess is never enough**, no matter how many guesses agree. Ten similar names are still not proof.
- **One point against wins over everything.** There is no "remove anyway" button.

## What you see in the review

| Entry | Evidence | In the list |
| --- | --- | --- |
| Verified cache | Proof, in a place that only holds files an app can make again, and nothing against | Preselected |
| Verified log | The same proof, in a log folder | Shown, not selected. You decide. |
| Verified settings or data | Proof, and nothing against | Shown, not selected. You decide. |
| Uncertain | Support only | Shown with the reason. Cannot be chosen. |
| Unknown | Guesses only, or the entry could not be read | Not offered as a leftover |
| Protected | Anything against | Blocked |

## The exact-identifier rule

Most apps have an identifier that the system uses for them. It looks like `com.example.notes`. Many apps name their
folders after it. The rule is:

> An entry counts as belonging to an app only if its name is **exactly** the app's identifier, and it sits in one of a
> **fixed list of places** where apps keep their own files.

What this means in practice, for the made-up app Example Notes with the identifier `com.example.notes`:

| Entry | Counts? | Why |
| --- | --- | --- |
| `Caches/com.example.notes` | Yes | Exact identifier, in a known place |
| `Caches/com.example.notes-pro` | No | A different identifier. It may be another app. |
| `Caches/com.example.notesync` | No | It only starts the same |
| `Application Support/Example Notes` | No | That is the display name, not the identifier. Another app can have the same name. |
| `Documents/com.example.notes` | No | Not one of the fixed places. Your documents are never searched. |

The rule leaves things behind on purpose. An app that keeps its files under its display name, or in an unusual place,
will have leftovers that SpiderCleaner does not offer. That is the price of not removing another app's files. Rules for
single apps may come later; each of them would need a test.

Three more checks come on top:

- **Is another installed app using the same identifier or the same folder?** Then the entry is shared, and blocked.
- **Is there a second copy of the app that the list does not show?** On macOS the list reads only `/Applications`,
  `~/Applications` and one folder level below them. A copy can lie anywhere else and use the same folders in
  `~/Library`. So after a removal SpiderCleaner asks macOS itself (Launch Services) whether it knows the
  identifier anywhere else. A copy in the Trash does not count. If macOS names one, or cannot answer, every
  leftover is shown and none can be chosen. The same question is asked again right before a move. The
  system's question has no way to say "I could not look", so SpiderCleaner asks for Finder in the same
  breath. If macOS does not name Finder either, that counts as no answer.
- **Is the entry still the same one right before the move?** If it was changed or replaced since the review, it is
  skipped.

**What that second check cannot see.** macOS knows a copy once Finder, the Dock, Spotlight or `open` has seen it.
A copy that was only ever started as a plain program from a terminal, or that lies on a disk that is not
connected, is not known to it. And the question is by the exact identifier: an app elsewhere whose identifier
only starts with the removed one is not found. For such a copy the leftovers can be moved while it still uses
them. The move can be undone from the recovery folder. This check ran on 2026-12-25 on a test Mac hosted by
GitHub: macOS answered yes while a second copy of a dummy application existed, and no after it was removed.
The author's test by hand on a Mac in daily use reported nothing about a second copy, so it says nothing new
about this check.

## The places, per system

Nothing is ever deleted directly on any system. On Windows the move is one rename of the opened object into the
opened recovery folder that refuses when the name is taken. Windows renames only inside one drive, so nothing is
ever copied. A file that another program holds open is not moved, and then no part of its folder is. Before a
move, and before anything is deleted for good, every file of the folder is asked whether a program is running
from it: Windows would move a folder with a running program in it without a word. If one is, or if a program
file cannot be asked, nothing is moved and the window says "A program in it is running, or one of its files is
in use." A program that is started in the moment between that check and the move is not seen.

| System | Places looked at, each for a name that is exactly the identifier |
| --- | --- |
| macOS | In `~/Library`: `Caches`, `HTTPStorages`, `WebKit`, `Logs`, `Preferences` (with `.plist`), `Saved Application State` (with `.savedState`), `Containers`, `Application Support` |
| Linux | `~/.var/app`, for a Flatpak |
| Windows | No identifier names folders there, so the rule is another one. See "Windows: what counts as a leftover" below. |

### Windows: what counts as a leftover

On Windows a program has no identifier that its folders are named after. What it has is its entry in the list of
installed programs, and that entry can name the folder the program was installed into. SpiderCleaner writes down
what the entry says right before it starts the uninstaller, and uses nothing else.

**The install folder that stayed behind can be chosen only when all of this is true:**

- The entry named exactly this folder as its install folder, at the moment before the uninstall.
- The folder lies inside `AppData\Local\Programs` of your own profile, the place for programs installed for one
  user. It is never that folder itself, never a drive, never the folder of Windows and never your profile.
- The program's own uninstaller lay inside that folder. An entry for your user alone is text that any program
  of yours can write, so the install folder it names is believed only when its uninstaller was there too. A
  program whose uninstaller lies somewhere else, and a Windows Installer (MSI) product, keep their folder
  shown and it cannot be chosen.
- No other installed program has anything to do with the folder. That is asked three ways for every entry,
  also for the ones Windows hides from its list: its install folder is this folder, one inside it or one
  around it; its uninstaller, its icon or another program it names lies in this folder; or one of those texts
  holds the end of this folder's path. Most real entries name no install folder at all, which is why the
  uninstaller and the icon count too.
- "The same folder" is decided by what the folders are on the disk, not only by how they are written: a short
  name (`C:\Users\LONGUS~1`), a link or a junction (`C:\Documents and Settings` leads to `C:\Users`) is the
  same folder under another text. If a folder another program names cannot be understood or cannot be read,
  lies on a network drive, or the list cannot be read, the answer is "another one does".
- It is a real folder. A link, a junction or a mounted drive on the way to it, or in its place, stops it. So
  does a file or folder in it whose name Windows reads differently from how it is written (a dot or a space
  at the end): such a folder is shown and cannot be chosen. A folder that holds a mounted drive is shown and
  cannot be chosen either, and a delete in the recovery folder stops at a mounted drive.
- It is still what you reviewed, right before the move.

It is never ticked for you. It is moved into the recovery folder with one rename, like every leftover, and can
be put back.

**A folder for all users** (in `Program Files`) that stayed behind is named with its path and with the reason:
changing it needs administrator rights. SpiderCleaner never asks for them, so such a folder can never be chosen.
A folder in any other place is named too, and can never be chosen either.

**A folder in `AppData\Roaming` or `AppData\Local` that is called like the program or its publisher** is shown
as "uncertain" and can never be chosen. A name is not proof: another program can have the same name, and a
publisher's folder is often shared by all of its programs.

Nothing else is looked at on Windows: no search by name anywhere else, nothing in the registry, no documents.

**What this rule cannot see.** An installed program that keeps files in the same folder and whose entry names
no path in it at all: a Windows Installer product without an install folder and without an icon, or a program
whose uninstaller and icon lie in another place. For that case the removed program must have had its own
uninstaller in the folder, or the folder cannot be chosen. If both conditions are met by mistake, the folder
can be chosen while another program still needs it. The move can be undone from the recovery folder. A program
whose entry names no install folder has nothing to offer. A home folder on a network drive is not supported:
the app says so and lists nothing. After
SpiderCleaner was closed and opened again, the note about an earlier uninstall is gone, and nothing of it can be
chosen any more.

**Tested.** On a Windows 11 test machine with a dummy program, in the engine's own tests: the uninstall, the
folder that stayed, the move into the recovery folder, the restore and the delete for good. The rules above
ran there against real folders with a made-up list of programs: a shared vendor folder, a foreign folder, a
short name of the profile, a junction outside the profile, a running program, a read-only program file. An
earlier version of the rules also ran through the app's window. A second drive was not there to test with.
One Windows Installer product was uninstalled in a test of its own: a dummy made for the test, installed for the
current user. Windows Installer removed its folder itself, so no leftover was there to look at. The same test
checks that the product is shown as installed for this user and without the hint about administrator rights.

**A place that cannot be read is not a clean place.** On macOS the data of other apps in `~/Library/Containers`
is closed to apps without Full Disk Access. SpiderCleaner then says "Could not be read" with the path, explains
the permission in two sentences and offers to open the system's settings. That holds when the folder itself
cannot be listed, when an entry in it cannot be opened, and for every other error while a place is looked at. It
never says that nothing was left while a place could not be read, and it never asks for a permission before it
is needed.

Not seen on a Mac yet: how macOS closes these folders in practice. It may list the folder and refuse only the
inside of each container, and it may show a question of its own the first time. Both cases lead to "Could not be
read". A hosted test machine cannot show this. The author's test by hand of the released 0.1.0 reported
nothing about it, so it is still not seen.

The rule can be switched off for real folders with one constant in the code
(`EXACT_ID_CLEANUP_ON_REAL_ROOTS` in `crates/core/src/exact_id.rs`). It is on, and the author decided on
2026-12-25 that it stays on. Off means: leftovers are still found and shown, and nothing can be moved.

## How each system uninstalls

SpiderCleaner uses one way per kind of application, the system's own, and has no second way when that fails.

- **macOS: to the Trash.** The system moves the application's bundle to your Trash. It stays there until you
  empty the Trash, and you can drag it back. Only an application that belongs to you is offered. An application
  that holds a system extension (a network filter, a driver, an endpoint agent) is listed only: macOS takes such
  an extension out only when the application is removed in Finder or by its own uninstaller. A running
  application is not closed for you. Only applications that run in your own session are noticed: one that runs
  in another user's session, and a background program that the system started from inside the application, are
  not.
- **Linux, Debian packages: apt answers, dpkg acts.** SpiderCleaner first asks apt, without any rights, what a
  removal would take along. If that is anything but the one package, the application is listed only. So is a
  package that is on hold, and one that apt itself warns about. If apt could not read all of its settings
  without administrator rights, its answer is not relied on and nothing is offered. The dialog shows the
  package. Then one command runs through the system's password prompt: `dpkg --remove` (or `--purge`) for that
  one package. dpkg cannot take a second package along: if another package needs this one by then, dpkg refuses
  and changes nothing. That matters because the password prompt can stay open for any length of time, and the
  system can change meanwhile. Packages that only this application needed stay installed. After the run the
  whole list of packages is compared with the one before: if anything else went away in that time, the result
  names it and is not called verified. Known side effect: a removal that dpkg refused leaves the package marked
  as "removal wanted" in dpkg's own list (`ri`, or `pi` after a refused purge). It stays installed and
  listed, and the result of the failed uninstall says so. In a real run `apt-get upgrade`, `dist-upgrade` and
  `autoremove` did not act on that note.
- **Linux, when the password prompt says no.** A prompt that you cancel is a cancelled uninstall. Anything
  else that keeps the removal from starting is a failed one: the password was not
  accepted or you are not an administrator, the session has no prompt to show, or a rule of the
  administrator refused. The result says which. If SpiderCleaner was started from a terminal in a session
  without a password dialog, the system asks in that terminal and the window waits.
- **Linux, "Nothing was changed" is checked, not assumed.** The prompt can stay open for any length of time.
  So after a prompt that was closed or refused, SpiderCleaner asks dpkg about the package once more and
  compares the answer with the list it read at the start. Only when the package is as it was is a closed
  prompt called cancelled, and a refused one a failure with "Nothing was changed". "As it was" means that dpkg's
  three status letters and the version are the same, letter for letter. If the package is gone, or anything
  in dpkg's record of it differs (another version, a hold, a note about its removal, a half-done state),
  the result is a failure that says what was seen and "Not verified". If dpkg cannot be asked, the result is a failure too, also after a closed prompt, and it never
  says that nothing was changed. These answers were tested with scripted tools only. In every run on a real
  system the package was as it was.
- **Linux, Flatpak:** `flatpak uninstall` for your own user, without a password. Its data folder is not deleted
  by that: it is a leftover you review.
- **Windows: the program's own uninstaller.** The entry of an installed program names a command. SpiderCleaner
  runs it only when it is one program with a full path, and never a command shell, a script host, an
  interpreter it knows by name, or anything below the folder of Windows itself. The list of such names is best
  effort. The dialog shows the program and its arguments before anything runs, and only that exact command is
  started: if the entry names another one by then, nothing is. The silent form of the command is never used:
  the uninstaller's own windows open. A Windows Installer product is removed with `msiexec /x` and the product
  code of its own entry. An entry that only points to the product code of another entry is listed only, and so
  is an entry of your user under the product code of a product for all users. Nothing from the registry is ever
  used as a path to delete.

SpiderCleaner never asks for administrator rights for itself and never sees a password. On Linux the system's
own prompt asks. On Windows an uninstaller may ask by itself, and SpiderCleaner allows that only for an entry
in the list of the machine, which only an administrator can write. **If SpiderCleaner itself was started with
administrator rights, it uninstalls nothing from the list of your own user.** Any program of your user can
write such an entry, and its uninstaller would run with SpiderCleaner's rights. Start SpiderCleaner the normal
way for those.

**For whom a Windows Installer product is installed is asked from Windows Installer.** It writes the entry of a
product for one user into the list of the machine too, so the place of the entry does not say it. The answer
is used for two things only. The wording: your own product is shown as "This user", and the dialog does not
say that anybody may ask for administrator rights. (A product that an administrator's policy installed for
you is "This user" too, and keeps the hint: what its removal asks for is not known.) And the offer: a product that Windows Installer does not
have for all users or for your account is listed with the reason and is not started, because Windows Installer
would only answer that it does not know the product. **The answer never decides what is started or with which
rights.** Those rules go by the place of the entry, as before: the command is `msiexec.exe /x` with the
product code of the entry's own key, an entry of your own user's list is never allowed to ask for rights, and
it is never run while SpiderCleaner is elevated. When Windows Installer does not answer, or names a product
for all users and for you at once, nothing is claimed: the product is shown as "All users", with the hint.
If the answer changes between the confirmation and the start (the dialog said "This user" and the product is
one for all users by then), nothing is started and you are asked again. Windows Installer also names a
product that is only advertised to you and not installed: it is shown as "This user" too.
Not tested: a product that a second user of the same computer really installed.

**"Verified removed" is said only after asking the system again.** On Windows many uninstallers copy themselves
to a temporary folder and end at once, so SpiderCleaner waits until the entry is gone, for up to 30 minutes. On
Windows "verified removed" means that the entry is gone from the list of installed programs. That list is the
system's own record. A folder the entry named gets a short time to go away too. If it still holds something
after that, it is not hidden and not deleted: it is what the program left behind, and the rule above says
whether it can be chosen. If the folder cannot be read at all, the result is "not verified". When an
uninstaller ends without an error and its entry stays, SpiderCleaner looks for three more minutes, because the
work may have been handed to another program. Then it says that the application is still listed, and does not
claim why. Anything else is shown as "not verified", with what was found.

## What the deny lists are, and are not

SpiderCleaner, the web view it runs on, parts of the system and security products are never offered. For each
system there is a list of names and makers. **These lists are best effort and will miss products.** A security
product of a maker that is not on the list is offered like any application. The barriers that do not depend on
a list are: who owns an application and whether it holds a system extension on macOS, what dpkg and apt say
about a package on Linux, and how Windows marks an entry.

The list for Linux also names the packages a desktop session is made of: GNOME, KDE Plasma, Xfce, Cinnamon,
MATE, LXQt, LXDE, Budgie, Unity and UKUI, the login screens and the display servers. The names were looked up
in the package archives of Debian 13, Ubuntu 24.04 and Ubuntu 26.04. Not named: sway, labwc, Enlightenment,
Lomiri and COSMIC. The applications of those desktops (a file manager, an editor) are offered like any other.

## What is never touched

- Your documents, pictures, downloads and desktop
- Files of other user accounts
- System folders and system components
- Folders that several apps share
- Links that lead out of the folder being looked at. They are not followed.
- Passwords and keys in the system's keychain or keyring
- SpiderCleaner itself and its recovery folder

## Icons are only read

Every application shows its own icon in the window. The confirmation dialogs are the system's own and stay
text only.

- **Reading an icon changes nothing on disk and runs nothing from the application.** macOS is asked for the
  picture it shows for the application. On Linux the icon file the desktop file names is read. On Windows
  the picture is taken out of the file the uninstall entry names (`DisplayIcon`), otherwise out of the
  uninstaller's own file. That file is opened as data and never started.
- **A missing icon never hides or blocks anything.** No icon means a tile with the first letter of the name.
  Snaps show no icon. Neither do MSI products that name no icon, nor Windows entries that are removed through
  a store command. An icon that cannot be read is never an error, and an uninstall never waits for one.
- **Only two formats reach the window: PNG and SVG.** A PNG has at most 1024 x 1024 pixels and 256 KiB. An
  SVG has at most 128 KiB and is screened: no embedded documents, no scripts, no pictures from outside, and
  only a few repeated parts. The screen is a heuristic, not a proof. An SVG is shown only as a picture,
  where the web view runs no script and loads nothing from outside. Everything else is "no icon".
- **A read that does not answer is given up:** after 2 seconds before an uninstall, after 10 seconds in the
  window.
- **Icons are kept in memory only:** at most 512, at most 32 MiB. They are never stored and never sent
  anywhere. After a restart, items of applications that are gone show the letter tile.
- **A fault found on a real Mac (2026-12-27):** 0.2.0 and 0.2.1 showed a letter for every application with
  its own icon file on macOS. 0.2.2 reads such an icon too. The part that asks macOS ran in a real
  test on a Mac hosted by GitHub (2026-12-26), with a dummy application that got the system's general icon;
  the test now also makes a dummy with its own icon. **Seen on a real Mac (2026-12-27):** the author's Mac
  showed the icons of its applications in the released 0.2.2.
  [Features](features.md#icons) says what was tested.

## Sizes are only read

The list shows how large each application is. The details of the opened application also show "Data it
keeps": the folders that carry its exact identifier, with their sizes.

- **Measuring only reads. It changes nothing on disk** and runs nothing from the application. On macOS the
  lengths of the files in the application bundle are added up. No file is opened for that: only the names in
  the folders and the length of each file are read. The folders of "Data it keeps" are added up the same way.
  On Linux and Windows the size of an application is not measured at all: it is the number the package system
  or the installer recorded (`Installed-Size`, Flatpak's own size, `EstimatedSize`), read together with the
  list.
- **A size that is not known is never shown as zero.** It is a dash in the list and "Not known" in the
  details. A number that cannot be right (0, a text where a number belongs, a form Flatpak does not print) is
  "not known" too. Nothing is guessed. A size that cannot be read is never an error, and nothing waits for one.
- **"More than" means a lower bound.** One walk reads at most 200000 names and goes at most 64 levels deep.
  Links are never followed, and a walk never leaves its volume. A folder that is closed to you is left out.
  Each of these ends that part of the walk, and the size then says "more than".
- **"Data it keeps" uses the places and the strict name rule of the search for leftovers**
  ([the exact-identifier rule](#the-exact-identifier-rule)), for an application that is in the list right now.
  For application bundles on macOS and for Flatpak applications only. Where no folder proves by its name whose
  it is, nothing is said: Windows programs, Linux packages, snaps and Homebrew casks get no such line. Neither
  do SpiderCleaner itself, system components and security products.
- **What is never opened.** While an application is installed, its folder in `~/Library/Containers` is named
  from the list of that folder, but not opened or measured. Opening it can make macOS ask for access to
  another application's data, and you only opened the details. The total then says "more than". After the
  uninstall the search for leftovers measures the folder as before. A link, and a folder on another volume,
  are named as "Not measured" too.
- **"Data it keeps" is information only: nothing can be chosen or moved there.** A measurement cannot lead to
  a move. It answers with a path as text, a number of bytes and a count, and with nothing a move or a delete
  could use. The engine keeps the two apart by type: a plan can be made only from a search for leftovers, and
  that search needs the proof of a verified removal. Choosing and moving still happens only after the
  uninstall, under Leftovers, with every check as before.
- **While a job runs, "Data it keeps" is not measured.** The job may be moving those very folders.
- **Sizes are kept in memory only.** They are never stored and never sent anywhere. When the list is read
  anew, they are asked again. What an application keeps is not kept at all: it is measured each time its
  details open.
- **At most four sizes and two measurements of "Data it keeps" run at once.**
- **Not tested yet:** a large application bundle on macOS (the walk ran on a Mac hosted by GitHub, with a
  dummy application), and whether macOS asks for access when only the names in `~/Library/Containers` are
  listed. [Features](features.md#sizes) says what was tested.

## You are asked before anything changes

Every step that changes something is confirmed in a dialog of the system, not of the app's own window: an
uninstall, a move to the recovery folder, a restore, a delete, a new journal.

- **The dialog shows what the app itself holds.** Its text is made from the stored plan, with the paths as the
  app knows them. The window only names the plan. It cannot pass a text, a path or an answer.
- **Only a press of the confirming button is a yes.** Escape, the close button and a dialog that goes away for any
  other reason count as no.
- **Return does not confirm a step that cannot be undone.** For an uninstall and for every delete, Cancel is the
  button the Return key presses. Seen on macOS and tested on Linux. On Windows the keys were typed into the
  dialogs of the running app on a test machine: Return, the space bar and Escape cancelled a delete, and
  Return and Escape cancelled an uninstall.
- **A delete names every item.** One "Delete for good" takes at most 12 items, so its dialog lists each of them.
  More than that is deleted in parts, with one dialog for each part. A move or a restore can be longer, because it
  can be undone: its dialog names the first 12 and counts the rest by application and category.

## If the app is closed in the middle of a job

The window does not close and the app's own Quit does nothing while a job runs or a dialog is open. A message
says why. The app never cancels a job by itself.

This does not cover every way an app can end. On macOS a quit from the Dock, a logout and a shutdown end the app
without asking it, and no system can stop a power cut. For that case each move is written to the journal first.
At the next start SpiderCleaner reads the journal and brings every unfinished move to a known state: finished,
undone, or marked "Needs attention" for you to look at. It never goes on deleting by itself.

## How an item in the recovery folder is recognised

When a leftover is moved, SpiderCleaner writes down what it is on the disk: the number of the volume and the
number of the file. Before a restore or a delete it looks again, and acts only on the very same object.

- **The file number is compared as it was written.**
- **The volume number is not compared with today's number.** A system can give the same disk another number
  after a restart: encrypted and logical volumes, btrfs and ZFS do, and so do disks that are found in another
  order. The number only ever stood for "the volume the recovery folder lies on", because nothing from another
  volume is ever moved into it. So that is how it is read: an item must lie on the volume the recovery folder
  lies on now, and have the recorded file number.
- **Something on another volume is still refused**, whatever its file number is. So is content that was
  changed or swapped.
- On Windows nothing changes by this: the number of a volume there stays the same.

**The limit.** A backup that is restored, or a home folder that is copied to a new disk, gives every file a
new number. The items then show as changed. They cannot be put back from the app, only deleted for good as
changed content. The files are still in the recovery folder, where you can take them out by hand.

## A full disk

Deleting for good is the step that frees space, and it needs a little space first, for its own records. On a
disk without a free byte it could not begin. So the recovery folder holds a file named `reserve` of 1 MiB
(1,048,576 bytes) that only keeps room.

- The room is given back before a "Delete for good", when the plan for a delete or an uninstall cannot be
  stored for lack of space, and when the app starts and its database or its start-up check answers that
  the disk is full.
- An uninstall keeps the room until it needs it. The system's uninstaller runs in the middle, and the disk
  can fill up meanwhile. The room must still be there afterwards, so that SpiderCleaner can write down that
  the application is gone. It is given back at the first record that finds the disk full.
- If the disk is full and there is no reserve, an uninstall answers that the disk is full. Before the
  uninstaller ran, nothing was changed. If the disk filled up while the uninstaller ran and 1 MiB was not
  enough, the application is gone and SpiderCleaner could not write it down: the list of applications then
  says the truth, the history shows the job as interrupted after the next start, and no leftover was
  touched. The record that the application is gone and the record of the job are two writes. Where the
  first still got through (seen on Windows), the application is in the list of removed applications and
  the answer is still that the disk is full.
- The file is written again when there is room: at start, and after a delete or an uninstall.
- A move into the recovery folder never uses it. A move frees nothing. It answers that the disk is full, and
  nothing is moved.
- Only the SpiderCleaner that holds the lock of the data folder gives the room back. The file belongs to the
  one that is at work. A second SpiderCleaner that is started on a full disk while the first runs a job
  leaves the file alone. It then opens for reading only, or says that the disk is full.
- A disk that was full before the reserve could ever be written still cannot be opened. The window then says
  "The disk is full": SpiderCleaner could not open its data, no application was changed and none of your
  files was moved away or deleted, free some space, then quit SpiderCleaner and open it again. It does not
  try again by itself, and it offers no reset.

Tested on Linux, on a volume of 6 MB without a free byte: the app's engine started, planned and deleted every
item for good, and five uninstalls ran: planned with room, planned on the full disk, without the reserve, and
with the disk filling up while the uninstaller ran, with and without the reserve. A start that cannot open
its data was tested there too, with the sample data of a development build and with the real mode on a
made-up home folder in a throwaway container. On Windows the same engine tests and the start of a development
build ran by hand on an NTFS volume of 32 MB in a disk file. The automatic checks make the small volume on
Linux only. Not tested: a full disk on macOS.

## Development builds cannot touch real apps

People who work on SpiderCleaner run it on computers they use every day. So a build made for development
(a debug build) follows one more rule: it may not act on real apps or real user folders. It only works with a
stand-in that has made-up apps in a test folder below the build's own data folder. The code that asks a real
system (the Trash of macOS, apt, the registry of Windows, starting a program) is not part of such a build: it
is compiled only into a release build, and a test for each such part checks that a debug build cannot even name
it. A banner on every screen says
that these are sample data. The identifiers of the made-up apps lie under `com.example`, a domain reserved for
examples, so none can be the identifier of a real app.

- This is decided when the program is compiled. There is no setting, flag or environment value that turns it off.
- A development build has its own identifier, `io.spidercleaner.desktop.dev`, and its own data folder. It does not
  share anything with an installed SpiderCleaner, and it refuses to start under the identifier of the released app.
- Only a release build with exactly the identifier `io.spidercleaner.desktop` may act on the real system. Any other
  combination is treated like a development build.
- The rule lives in `crates/core/src/safety.rs` and has its own tests. The list of every condition, with the
  test that proves it, is in [architecture.md](architecture.md), section 13.13.
- The tests that use a real system work only with dummy applications they install themselves, and only on
  machines made for that: throwaway containers, a test machine, hosted runners. They refuse to run anywhere else.
- If you find a way to make a development build act on real apps or folders, that is a security problem. Please
  [report it privately](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories/new).

## What SpiderCleaner does not promise

It does not promise that every trace of an app is found. It reports what it verified as removed, what it moved, and
what it left alone and why.
