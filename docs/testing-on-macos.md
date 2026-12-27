# Testing the released app on a Mac

> **Status:** the author went through this list on 2026-12-25 and 26, with the released version 0.1.0 on his
> own Mac in daily use. It was one Mac and one person, by hand, with applications he chose. What he reported
> is under "The result for version 0.1.0" below. Before that, the macOS part had run on 2026-12-25 on a test
> Mac hosted by GitHub, with dummy applications: the system moved them to the Trash with their content, macOS
> answered whether it knows a second copy, and a running dummy was refused and not closed. Still not seen on
> any Mac: the refusal without the App Management permission, and Full Disk Access. An update was seen later,
> once: his Mac updated itself from 0.1.0 to 0.2.0 on 2026-12-27.

This is the test by hand with the **released** app from the release page. It takes about 30 minutes. The
author runs it after every release that changes the macOS part. Anyone who wants to test the released app on
a Mac can follow it, and a report is welcome as an
[issue](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues/new/choose).

No script runs it: a released build is the only build that can touch real applications, and it must only
ever do that with a person watching.

## The result for version 0.1.0

The author's report, 2026-12-25 and 26. The dmg was downloaded from the release page with a browser.

| Step | Reported |
| --- | --- |
| 1. Install | Gatekeeper accepted the app, and it started. |
| 4. Uninstall | Worked, case A: the application was uninstalled and lay in the Trash. macOS refused nothing, so case B (App Management, "Open Settings") was **not seen**. |
| 6. Full Disk Access | **Nothing reported.** Not seen. |
| 7. Move to the recovery folder | Worked: leftovers were moved to the recovery folder. |
| 8. Restore | Worked: "Restore" put a leftover back, and "Put Back" in the Trash returned the application. |
| 10. The window itself | The reload keys did not load the window again. VoiceOver was **not tried**. |
| 11. Clean up | Worked: "Delete for good" removed three items, and the journal of the recovery folder was consistent afterwards. |

The steps that are not in the table were not reported one by one. Not seen in this test: the App Management
refusal and its hint, Full Disk Access, an update on macOS (seen later, on 2026-12-27), a full disk, and
VoiceOver. One test by hand on one Mac does not show how other Macs, other versions of macOS or other
applications behave.

## Rules for this test

- Use only the test application from step 2. Do not uninstall anything you want to keep, not even to "see if it
  works". The Trash and the recovery folder make a mistake reversible, and on one Mac they did. Your Mac is
  another one.
- Have a current backup (Time Machine) before the first run.
- Do not empty the Trash and do not press "Delete for good..." until the last step says so.
- When something looks wrong, stop. Take a screenshot. Do not try to repair it with the app.

## What you need

- A Mac with macOS 15 or later. Write down the macOS version and whether it is Apple silicon or Intel.
- The dmg from the release page: `SpiderCleaner_X.Y.Z_universal.dmg`.
- One harmless free application to install and remove. It must be one that you download yourself and drag
  into the Applications folder. Not from the App Store, not an installer package (`.pkg`), not from Homebrew:
  SpiderCleaner lists those only.
  A good one is a small sandboxed app, for example the text editor CotEditor from its own GitHub release page
  (not its App Store version). A sandboxed app keeps its data in `~/Library/Containers`, which is the folder
  macOS guards, so it shows step 6 as well.

## 1. Install SpiderCleaner

1. Open the dmg and drag SpiderCleaner into Applications. Open it from there.

**Correct:** macOS opens it after the usual question "downloaded from the Internet, are you sure". There is no
warning that the developer cannot be verified and no warning about malware. The window shows "Applications" and
a list. There is no banner about sample applications.

**Wrong:** any Gatekeeper warning that offers only "Move to Trash". A list with made-up applications.

2. Open About. Open Settings.

**Correct:** About shows the version of the release. Settings has the switch for automatic updates, switched
on. "Check for updates" answers that the app is up to date.

3. Look for these in the list, without pressing anything: an App Store application, SpiderCleaner itself, and
   an application of the system such as Safari if it is listed.

**Correct:** each of them is listed only. Its details say why, and there is no "Uninstall..." button.
SpiderCleaner never offers to uninstall itself.

## 2. Install the test application

1. Download it, drag it into Applications, open it once, type a few words or change one setting, and quit it.
   That makes it write its own files.
2. In SpiderCleaner press "Refresh". Find the test application and open its details.
3. Write down the **identifier** the details show (it looks like `com.example.editor`).

**Correct:** the application is in the list, with its version, and the details offer "Uninstall...".

## 3. A running application is refused

1. Open the test application again and leave it running.
2. In SpiderCleaner press "Refresh" and open the details of the test application.

**Correct:** its status is "Running". The details say "The application is running. Quit it first." There is
nothing to press that would uninstall it. If "Uninstall..." is still offered and you press it, SpiderCleaner
must refuse with the same sentence and remove nothing. It never closes an application for you.

3. Quit the test application and press "Refresh". **Correct:** "Uninstall..." is offered again.

## 4. Uninstall

1. Press "Uninstall...". Read the dialog.

**Correct:** a dialog of macOS itself, not a part of the app's window. It names the test application and its
place, and says it will be moved to the Trash. The Return key does not confirm by accident.

2. Press Cancel once. **Correct:** nothing happened, the application is still in Applications.
3. Press "Uninstall..." again and confirm.

Now one of two things happens.

**A. macOS lets it through. Correct:** the result says "Verified removed". The application is gone from the
Applications folder and lies in the Trash. In the Trash, a right click offers "Put Back".

**B. macOS refuses (App Management).** macOS lets an app move another developer's application only with the
permission "App Management". macOS may show a notification of its own that SpiderCleaner was prevented from
modifying apps.
**Correct:** SpiderCleaner says "Not removed. macOS did not let SpiderCleaner move this application.", explains
the permission in a few sentences and offers "Open Settings". The application is still in Applications,
untouched. SpiderCleaner did not ask for this permission before, at start or in a welcome screen.
Then: press "Open Settings". In System Settings, Privacy & Security, App Management, switch SpiderCleaner on.
macOS may ask to quit and reopen SpiderCleaner. Do step 4 again. Now A must happen.

Write down which of A and B you saw first, and the exact words of any notice from macOS.

**Wrong, in every case:** the application disappears without lying in the Trash. The result says "Verified
removed" while the application is still in Applications. Any other application changes.

## 5. Leftovers

1. Press "Look for leftovers" (or open Leftovers and choose the test application).

**Correct:** a list of entries in your Library whose name is exactly the identifier from step 2. For example
`~/Library/Preferences/<identifier>.plist`, `~/Library/Caches/<identifier>`,
`~/Library/Containers/<identifier>`. Each has a category and a size. Only caches are ticked beforehand.
Settings and data are not ticked. Nothing with only a similar name is offered.

2. In Finder, open `~/Library` (Go menu, hold Option) and compare: every entry SpiderCleaner lists is really
   there, and it lists nothing that belongs to another application.

## 6. A folder macOS keeps closed (Full Disk Access)

macOS keeps `~/Library/Containers` closed to apps without "Full Disk Access". Which of these you see depends on
macOS, and nobody has reported it yet, so it is one of the things this test has to find out:

**Correct, case 1:** SpiderCleaner says "Could not be read" with the path, explains "Full Disk Access" in two
sentences and offers "Open Settings". It does **not** say that nothing was left there. macOS may also show a
question of its own ("SpiderCleaner would like to access data from other apps").

**Correct, case 2:** the entry in Containers is listed like the others, because macOS allowed the look.

If you saw case 1: press "Open Settings", switch SpiderCleaner on under Full Disk Access, go back and look
again. Now the Containers entry must be listed.

**Wrong:** SpiderCleaner asks for Full Disk Access before you looked for leftovers. It says "nothing left"
while a place could not be read.

Write down which case you saw and the exact words of any question from macOS.

## 7. Move to the recovery folder

1. Tick two or three entries. Take at least one settings file and, if there is one, the Containers entry.
2. Press "Move to recovery folder...". Read the dialog. **Correct:** a dialog of macOS that names each chosen
   path. Confirm.

**Correct:** the result says the entries were moved. In Finder they are gone from their place in `~/Library`.
The Recovery screen lists them with their original place, the application, the size and the state "In the
recovery folder". Nothing was deleted: the recovery folder lies in
`~/Library/Application Support/io.spidercleaner.desktop/recovery`. Look at that folder in Finder, but change
nothing in it.

An entry that could not be moved safely is skipped and named, with the reason. That is correct too. It is
never deleted in place of a move.

## 8. Restore

1. In Recovery, tick one of the entries and press "Restore...". Confirm in the dialog.

**Correct:** the state becomes "Restored". In Finder the entry is back at its original place, with its content.
Open a restored settings file or folder and see that it is the same as before.

2. Put the application back too: in the Trash, right click it, "Put Back". Open it.

**Correct:** it starts and still has the setting or the text from step 2 that belonged to the restored entry.

3. Leave the other entries in the recovery folder.

## 9. History, and a restart

1. Open History. **Correct:** the uninstall, the move and the restore are there, in order, with the right
   names and times.
2. Quit SpiderCleaner and open it again. **Correct:** Recovery and History show the same as before.

## 10. The window itself

1. In History, press Cmd+Shift+R, then F5 (fn+F5 on a laptop). Right click an empty part of the window.

**Correct:** the window is not loaded again, and the menu that opens, if one opens, does not offer "Reload".
If the window does load again, say so: nothing is lost by it, but it is a finding.

2. In the list, look for an application from the App Store and open it. Do not uninstall anything.

**Correct:** no "Uninstall" button, and the sentence "Installed from the App Store. Remove it in Finder: open
Applications and move it to the Trash."

3. Make the window as small as it goes. Walk through the five screens.

**Correct:** nothing is cut, and every button can be reached. Recovery and History may scroll sideways.

4. If you use VoiceOver: turn it on and walk through Applications and Leftovers. Nobody has listened to the
   app with a screen reader yet (also not in the test of version 0.1.0). Report what was not named or made no sense.

## 11. Clean up

1. Uninstall the test application once more with SpiderCleaner, look for leftovers, and move what is offered.
2. Now, and only for the entries of the test application: in Recovery, tick them and press "Delete for
   good...". Read the dialog: it names each entry. Confirm.

**Correct:** the entries are gone from Recovery and from the recovery folder in Finder. History says so.

3. Empty the Trash if you want the test application gone for good.

## What to report back

For each step: "as written", or what you saw instead. Please include:

- The macOS version and the Mac (Apple silicon or Intel).
- The version of SpiderCleaner from About.
- The name and the identifier of the test application.
- Step 4: A or B first, and macOS's own words.
- Step 6: case 1 or case 2, and macOS's own words.
- A screenshot of every dialog and every result, also the correct ones.
- Anything the app said that was not true, even once. For example "Verified removed" for something that was
  still there, or "nothing left" for a folder that was closed.
- Anything that changed on the Mac that this page did not announce.

## What this test does not cover

- An application that belongs to root, an installer package, a Homebrew cask and an App Store application:
  they are listed only, so there is nothing to run.
- An application with a system extension (a network filter, an endpoint agent): listed only.
- A second copy of the same application in another folder. SpiderCleaner asks macOS about it and then offers
  no leftovers. To see it, keep a copy of the test application in `~/Downloads`, open that copy once, then
  uninstall the one in Applications: every leftover must be shown and none can be ticked.
- Quitting the app, logging out or shutting down in the middle of a job.
- An update from this version to the next. Since 0.2.0 an installed 0.1.0 can show it: the app finds it
  within a day or with "Check for updates", downloads it in the background and shows "Restart to update". It
  never restarts by itself. (On Linux and Windows the released 0.1.0 did update itself to 0.2.0 on
  2026-12-26. On macOS the author's Mac updated itself from 0.1.0 to 0.2.0 on 2026-12-27. The Dock then
  showed a second SpiderCleaner icon until the app was closed and opened again. Later versions end before the
  new one is opened. To check it: after "Restart to update" the Dock must show one icon. The author saw
  that on 2026-12-27 with the update from 0.2.1 to 0.2.2; the update to 0.2.1 still showed two, because
  the old version did that restart.)
