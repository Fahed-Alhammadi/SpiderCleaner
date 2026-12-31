// What the README, the guides and the website must all say, or must not say any more. One home for the words:
// public-pages.test.ts holds the pages of the repository to them (CI), website.test.ts the website (the
// workflow Website). No test is in both.

export const RELEASES = 'https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest'
/** The files a person downloads, as the release workflow names them (docs/releasing.md, the table at the top). */
export const DOWNLOADS = ['SpiderCleaner_X.Y.Z_universal.dmg', 'SpiderCleaner_X.Y.Z_x64-setup.exe', 'SpiderCleaner_X.Y.Z_amd64.deb', 'SpiderCleaner_X.Y.Z_amd64.AppImage']

/** Words of the time before the first release. */
export const BEFORE_THE_RELEASE = /before the first release|until the first (one|release)|with the first upload|first release will|will be added with the first release/i
export const IN_DEVELOPMENT = /in development[.,]/i
/** What was true before 2026-12-25 and is not any more. */
export const MAC_NEVER_RAN = /not run on a real Mac yet|never run on a real Mac|compiled and (has )?never run|has not run on a Mac yet/
export const MADE_UP_SYSTEMS_ONLY = /macOS was tested with made-up systems only|Tested with made-up systems only\.\*\*/
/** What was true until the author's test on a real Mac of 2026-12-25 and 26. */
export const BEFORE_THE_TEST_BY_HAND = /least tested|tested less than|not yet (as the packaged app )?on a Mac in daily use|never as the packaged app|has not run (as the packaged app )?on a Mac in daily use|has never run on a Mac in daily use|test by hand follows|tests (that|the packaged app|macOS) by hand|not proven on a Mac/i
/** One test by hand is not turned into more than it was. */
export const MORE_THAN_IT_WAS = /fully tested|thoroughly tested|as well tested as|tested as well as|well tested on macOS|proven on (a Mac|macOS)/i
/** What no run and no person has shown on macOS. */
export const NOT_SEEN = /[Nn]ot seen.{0,400}App Management.{0,300}Full Disk Access/
/** Not open any more: the author's Mac updated itself on 2026-12-27. */
export const UPDATE_ON_MACOS_OPEN = /No update has been seen on macOS|Full Disk Access,? and an update on macOS|Full Disk Access, an update on macOS\./
/** Not open any more: "Put Back" was seen in the test by hand. */
export const PUT_BACK_OPEN = /[Nn]ot (seen|shown)( yet| there)?:[^.]{0,300}Put Back/
