/**
 * Every text of the interface, in English, in one place.
 *
 * Rules: short plain sentences. Each sentence is whole, none is put together from parts, so a count has its
 * own singular and plural sentence. The app never says that an uninstall was complete. It says only what it
 * verified. Only the outcome `completed` is worded as a success.
 */
import words from '../contract/words.json'
import type {
  AccessGap,
  ActionKind,
  ActionOutcome,
  Appearance,
  BlockReason,
  Category,
  Contradiction,
  DocumentId,
  EntryState,
  ErrorCode,
  InstallSource,
  InstalledFor,
  JobKind,
  JobOutcome,
  LinkId,
  NotRemoved,
  ObjectKind,
  OutsideReason,
  Platform,
  ReadOnlyReason,
  Scope,
  SkipReason,
  Stage,
  UnavailableReason,
  UninstallMethod,
  UpdateStep,
} from './ipc'

const n = (count: number, one: string, many: string): string => (count === 1 ? one : many.replace('{n}', String(count)))

export const t = {
  appName: 'SpiderCleaner',
  navLabel: 'Main',
  routes: {
    applications: 'Applications',
    leftovers: 'Leftovers',
    recovery: 'Recovery',
    history: 'History',
    settings: 'Settings',
  },

  // The size of an application or of what it keeps. A size that is not known is never written as zero.
  size: {
    moreThanLead: 'more than',
    moreThan: (size: string) => `more than ${size}`,
    notKnown: 'Not known',
  },

  common: {
    refresh: 'Refresh',
    tryAgain: 'Try again',
    checkAgain: 'Check again',
    back: 'Back',
    done: 'Done',
    cancel: 'Cancel',
    dismiss: 'Dismiss',
    copy: 'Copy',
    copied: 'Copied',
    loading: 'Loading',
    unknownVersion: 'Version not known',
    noPublisher: 'Publisher not known',
    notMeasured: 'Not measured',
    opensInBrowser: 'opens in the browser',
  },

  banner: {
    regionLabel: 'Notices',
    sample:
      'Sample data. These applications are made up and live in a test folder. Nothing on this computer is changed.',
    readOnly: 'Another SpiderCleaner process is working on the data folder. This window only reads.',
    journalDamaged: (line: number) =>
      `The journal of the recovery folder is damaged at line ${line}. Nothing can be uninstalled, moved, restored or deleted until a new journal is started.`,
    startNewJournal: 'Start a new journal...',
    rebuildDeclined: 'No new journal was started. Nothing was changed.',
  },

  /** Why a button that plans or runs is disabled. Always shown as text next to it. */
  disabled: {
    readOnly: 'Not possible now. Another SpiderCleaner process is working on the data folder.',
    journalDamaged: 'Not possible until a new recovery journal is started.',
    jobRunning: 'Not possible while a job is running.',
  },

  unavailable: {
    heading: {
      'no-adapter': 'Not available in this build',
      'sample-unsupported': 'Sample data is not available on this system',
      'sample-damaged': 'The sample data cannot be opened',
      'home-not-local': 'Not supported: your home folder is on a network drive',
      'disk-full': 'The disk is full',
      'open-failed': 'SpiderCleaner could not open its data',
    } satisfies Record<UnavailableReason, string>,
    body: {
      'no-adapter':
        'This build of SpiderCleaner may not list or uninstall applications. It reads and changes nothing on this computer.',
      'sample-unsupported':
        'A development build shows made-up applications in a test folder. That test folder cannot be made on this system yet.',
      'sample-damaged':
        'The test folder of this development build is incomplete or damaged. Reset the sample data to get a fresh set.',
      'home-not-local':
        'SpiderCleaner works only when your home folder lies on a drive of this computer. Yours is on a network path, so nothing is listed and nothing was read or changed.',
      'disk-full':
        'SpiderCleaner could not open its data because the disk has no free space left. No application was changed, and none of your files was moved away or deleted. Free some space, then quit SpiderCleaner and open it again.',
      'open-failed':
        'SpiderCleaner could not open your home folder or its own data folder below it. No application was changed, and none of your files was moved away or deleted.',
    } satisfies Record<UnavailableReason, string>,
    startFailedHeading: 'SpiderCleaner could not start',
    startFailedBody: 'The window got no answer from the app. Nothing was read or changed.',
  },

  errors: {
    heading: 'That did not work',
    byCode: {
      unavailable: 'This is not available in this version.',
      busy: 'Another SpiderCleaner process is working on the data folder. Nothing was changed.',
      'job-running': 'A job is still running. Wait for it or cancel it first.',
      'journal-damaged': 'The journal of the recovery folder is damaged. Start a new journal first.',
      'unknown-plan': 'The plan is no longer on hand. Nothing was changed. Start again.',
      'plan-expired': 'The question was open for more than five minutes. Nothing was changed. Start again.',
      'plan-not-ready': 'The plan can no longer be started. Nothing was changed. Start again.',
      'plan-invalid': 'The plan did not pass the checks. Nothing was changed.',
      'unknown-app': 'The application is no longer in the list. Read the list again.',
      blocked: 'This application may not be uninstalled.',
      'not-removed': 'The application is installed again. Nothing is offered.',
      'removal-not-on-hand':
        'Leftovers can be looked for only until SpiderCleaner is closed after the uninstall.',
      'unknown-scan': 'The list of leftovers is out of date. Look for leftovers again.',
      'unknown-candidate': 'The list of leftovers is out of date. Look for leftovers again.',
      'not-selectable': 'One of the chosen leftovers may not be moved. Nothing was changed.',
      'nothing-selected': 'Nothing is chosen.',
      'unknown-item': 'An item is no longer in the recovery folder. Read the list again.',
      'item-not-ready': 'An item is not in a state that allows this. Read the list again.',
      'not-changed': 'The content is as it was moved in. Use "Delete for good..." for it.',
      'too-many-items': 'Too many items for one confirmation. Choose fewer and delete them in parts.',
      'wrong-root': 'The plan belongs to another data folder. Nothing was changed.',
      'permission-needed': 'The system did not allow it. A permission is missing. Nothing was removed.',
      'preview-changed':
        'What would be removed has changed since you confirmed. Nothing was removed. Try again.',
      'not-prepared': 'The uninstall was not started in time after it was prepared. Nothing was removed. Try again.',
      'system-failed':
        'A question to the system failed, so SpiderCleaner stopped there. Read the list again to see what is installed.',
      'bad-argument': 'The app refused the request. Nothing was changed.',
      'sample-only': 'This works only with sample data.',
      'update-unavailable': 'Updates are off in this build.',
      'update-not-ready': 'The update is not ready yet.',
      'link-unavailable': 'This link has no destination in this version.',
      'document-unavailable': 'This text is not part of this version.',
      'disk-full':
        'The disk is full, so SpiderCleaner stopped. Nothing is lost: what was already moved is in the recovery folder. Free some space and try again.',
      storage: 'SpiderCleaner could not read or write its own data.',
      internal: 'Something went wrong inside SpiderCleaner. Nothing more was changed.',
    } satisfies Record<ErrorCode, string>,
    unknown: 'The app did not answer as expected. Nothing more was changed.',
  },

  job: {
    confirming: 'Answer the question in the dialog.',
    ended: {
      heading: 'A job ended while another screen was open.',
      unseenHeading: 'A job ended that this window did not follow from its start.',
      unknownOutcome: 'How it ended is in History.',
      history: 'Show in History',
      dismiss: 'Dismiss',
    },
    planLabel: (digits: string) => `Plan ${digits}`,
    planHint: 'The dialog shows the same plan number.',
    preparing: 'Preparing',
    stage: {
      preflight: 'Checking before the start',
      'native-uninstall': 'The uninstaller of the system is running',
      verify: 'Checking that the application is gone',
      quarantine: 'Moving to the recovery folder',
      restore: 'Putting back',
      purge: 'Deleting for good',
    } satisfies Record<Stage, string>,
    stageShort: {
      preflight: 'Preflight',
      'native-uninstall': 'Uninstaller',
      verify: 'Check',
      quarantine: 'Move',
      restore: 'Restore',
      purge: 'Delete',
    } satisfies Record<Stage, string>,
    count: (done: number, total: number) => `${done} of ${total}`,
    cancel: 'Cancel',
    cancelRequested: 'Stopping after the current step',
    uninstallerNote: 'An uninstaller that has started may not stop.',
    declined: 'Cancelled in the dialog. Nothing was changed.',
    kind: {
      uninstall: 'Uninstall',
      cleanup: 'Move to recovery folder',
      restore: 'Restore',
      purge: 'Delete for good',
      reconcile: 'Check after an unfinished job',
    } satisfies Record<JobKind, string>,
    outcome: {
      completed: 'Completed',
      partial: 'Partly done',
      failed: 'Failed',
      skipped: 'Skipped',
      cancelled: 'Cancelled',
      interrupted: 'Interrupted',
    } satisfies Record<JobOutcome, string>,
    running: 'Running',
  },

  // How an application got onto the computer and for whom it is installed. The native dialog names both
  // too, so the words live in one place, `contract/words.json`: the window reads them from there, and a test
  // holds the dialog of the Rust side to the same file.
  source: words.source satisfies Record<InstallSource, string>,
  scope: words.scope satisfies Record<Scope, string>,
  /** For whom it is installed, where the system's own records know better than the place of the entry. */
  installedFor: words.installedFor satisfies Record<InstalledFor, string>,

  blocker: {
    short: {
      running: 'Running',
      'needs-admin': 'Needs administrator rights',
      'security-product': 'Security product',
      'system-component': 'Part of the system',
      'self-or-runtime': 'SpiderCleaner itself',
      'unsupported-source': 'Not supported yet',
    } satisfies Record<BlockReason, string>,
    sentence: {
      running: 'The application is running. Quit it first, then read the list again.',
      'needs-admin': 'Uninstalling it needs administrator rights. This version does not ask for them.',
      'security-product': 'It is a security product. SpiderCleaner does not uninstall security products.',
      'system-component': 'It is a part of the system. SpiderCleaner does not uninstall system components.',
      'self-or-runtime': 'It is SpiderCleaner itself or something it needs to run.',
      'unsupported-source': 'This kind of installation is not supported yet.',
    } satisfies Record<BlockReason, string>,
  },

  /**
   * Why an application of a real system is listed only. One whole sentence per reason. A reason that is a
   * blocker (`{ denied }`) uses the sentence of that blocker.
   */
  readOnly: {
    'app-store': 'Installed from the App Store. Remove it in Finder: open Applications and move it to the Trash.',
    'not-owned-by-user':
      'This application belongs to the system or to another user. SpiderCleaner does not ask for administrator rights on macOS.',
    'installed-by-package':
      'An installer package put this application here and may have put files in other places. Use the uninstaller of its maker.',
    homebrew: 'Homebrew manages this application. Remove it with Homebrew.',
    'system-extension':
      'This application holds a system extension. macOS takes that out only when the application is removed in Finder or by its own uninstaller. Remove it there.',
    duplicate: 'This application is installed more than once. SpiderCleaner cannot tell the copies apart.',
    snap: 'Snaps are listed only. Remove it in the App Center.',
    'flatpak-system-wide':
      'This Flatpak is installed for all users. Only Flatpaks of your own user can be removed here.',
    'essential-package': 'The system needs this package.',
    'held-package':
      'This package is on hold in the package system, so it is not changed. Release the hold first if you want to remove it.',
    'would-remove-others': 'Removing this package would also remove other packages. SpiderCleaner does not do that.',
    // Not reached on a real Windows in this version: Microsoft Store apps are not listed there at all. Kept
    // for the day they are, and shown by sample data.
    msix: 'An app from the Microsoft Store is listed only. Remove it in Settings, Apps.',
    'no-uninstaller': 'This entry names no uninstaller.',
    'unsafe-uninstall-command':
      'SpiderCleaner could not read the uninstall command of this entry safely, so it does not run it. Remove it in Settings, Apps.',
    'elevated-process':
      'SpiderCleaner is running with administrator rights. An application that is installed for your user only is not uninstalled then. Start SpiderCleaner without administrator rights.',
    'not-installed-for-this-user':
      'Windows Installer has this product for another user of this computer, or its entry is left over. It is not installed for your user, so it cannot be removed from here. The user who installed it can remove it.',
    running: 'The application is running. Quit it first. SpiderCleaner does not close applications.',
  } satisfies Record<Exclude<ReadOnlyReason, object>, string>,

  /** What an uninstall does, by the system's own way for this application. */
  method: {
    'mac-trash':
      'SpiderCleaner moves the application to the Trash and then checks that it is gone. You can put it back from the Trash until you empty it. You confirm it in a dialog first.',
    'apt-remove':
      'SpiderCleaner asks the package system to remove this one package and then checks that it is gone. The system asks for your password. You confirm it in a dialog first.',
    'flatpak-user':
      'SpiderCleaner asks Flatpak to remove this application for your user and then checks that it is gone. You confirm it in a dialog first.',
    'windows-uninstaller':
      'SpiderCleaner starts the uninstaller of this application, waits for it and then checks that the application is gone. You confirm it in a dialog first.',
    'windows-msi':
      'SpiderCleaner asks Windows Installer to remove this application and then checks that it is gone. You confirm it in a dialog first.',
  } satisfies Record<UninstallMethod, string>,

  /** A permission of the system that is missing. Explained where it showed, never asked for ahead of need. */
  access: {
    openSettings: 'Open Settings',
    opening: 'System Settings was asked to open.',
    notRemoved: 'Not removed. macOS did not let SpiderCleaner move this application.',
    explain: {
      'mac-app-management':
        'macOS refused the move. Often the reason is the permission "App Management": without it macOS lets no app move other applications. You can give it in System Settings, Privacy & Security, App Management, and then try again. If SpiderCleaner has that permission already, the reason is another one: the application is locked in Finder (Get Info, Locked), or your user may not change the folder it lies in.',
      'mac-full-disk-access':
        'macOS keeps these folders closed to apps without "Full Disk Access". You can give it in System Settings, Privacy & Security, Full Disk Access. Then look again.',
    } satisfies Record<AccessGap, string>,
  },

  apps: {
    /** What a system lists only or not at all. One line under the heading, on a real system. */
    platformNote: {
      macos:
        'Applications from the App Store, from installer packages and from Homebrew are listed only. So are applications of the system or of another user. Only the two Applications folders and one level below them are read.',
      linux:
        'Snaps and Flatpaks for all users are listed only. A package is listed when it has an entry in the application menu.',
      windows:
        'Apps from the Microsoft Store are not listed in this version. "Verified removed" means that the entry is gone from the list of installed programs. A folder the application left behind is shown under Leftovers.',
    } satisfies Record<Platform, string>,
    count: (count: number) => n(count, '1 application', '{n} applications'),
    countOf: (shown: number, all: number) => `${shown} of ${all} applications`,
    incomplete: 'The list may be incomplete. A part of the system could not be read.',
    search: 'Search',
    searchLabel: 'Search by name, publisher or identifier',
    sourceFilter: 'Source',
    allSources: 'All sources',
    show: { label: 'Show', all: 'All applications', offered: 'Can be uninstalled', listed: 'Listed only' },
    sort: {
      label: 'Sort',
      by: (column: string) => `Sort by ${String(column).toLowerCase()}`,
      order: {
        'name-up': 'Name, A to Z',
        'name-down': 'Name, Z to A',
        'size-down': 'Size, largest first',
        'size-up': 'Size, smallest first',
        'installed-down': 'Installed, newest first',
        'installed-up': 'Installed, oldest first',
      } as Record<string, string>,
    },
    // Shown beside the count while the list is sorted by size and not every size is there yet.
    measuring: (done: number, all: number) => `Measuring sizes: ${done} of ${all}`,
    col: { name: 'Name', version: 'Version', source: 'Source', size: 'Size', status: 'Status' },
    tableLabel: 'Installed applications',
    canUninstall: 'Can be uninstalled',
    empty: 'No applications were found.',
    noMatch: 'No application matches.',
    clearFilters: 'Clear filters',
    detail: {
      heading: 'Details',
      publisher: 'Publisher',
      version: 'Version',
      identifier: 'Identifier',
      source: 'Source',
      scope: 'Installed for',
      location: 'Location',
      size: 'Size',
      // No system keeps a clean install date: an update often sets it anew. So the label says both.
      installed: 'Installed or updated',
      // What the application keeps on this computer under its exact identifier. Shown, never chosen here.
      data: {
        heading: 'Data it keeps',
        summary: (size: string, places: number) => n(places, `${size} in 1 place`, `${size} in {n} places`),
        listLabel: 'What this application keeps, by place',
        none: 'No data folder with this application\u2019s identifier was found.',
        note: 'Information only. What is left after the uninstall is shown under Leftovers.',
      },
      asking: 'Asking the system about this application',
      listedOnly: 'Listed only',
      purge: 'Also remove system settings',
      purgeHint:
        'Removes the settings of the package for the whole system too. Settings in your home folder are not touched.',
      copyIdentifier: 'Copy the identifier',
      identifierCopied: 'Identifier copied',
      uninstall: 'Uninstall...',
      whatHappens:
        'SpiderCleaner starts the uninstaller of the system and then checks that the application is gone. You confirm it in a dialog first.',
      close: 'Close details',
      backToList: 'Back to the list',
    },
    stagesLabel: 'Steps of the uninstall',
    result: {
      verified: 'Verified removed',
      verifiedBody: (name: string) =>
        `SpiderCleaner read the list of applications again. ${name} is no longer in it.`,
      lookForLeftovers: 'Look for leftovers',
      notRemoved: 'Not removed',
      notVerified: 'Removal not verified',
      noLeftovers: 'Leftovers are not offered, because the removal is not verified.',
      reason: {
        'native-failed': 'The uninstaller of the system reported a failure.',
        cancelled: 'The uninstall was cancelled. The application is still installed.',
        'needs-restart':
          'The uninstaller says the removal finishes after a restart. Until then the application may still be in the list, and leftovers are not looked for.',
        'still-installed': 'The uninstaller said it was done, but the application is still in the list.',
        'inventory-incomplete':
          'The list of applications could not be read completely after the uninstall, so nothing is verified.',
      } satisfies Record<NotRemoved, string>,
      blocked: 'The uninstaller was not started.',
      unknownReason: 'The removal could not be verified.',
      exitCode: (code: number) => `Exit code ${code}`,
      uninstallerSaid: 'What the uninstaller said',
    },
  },

  category: {
    cache: 'Cache',
    logs: 'Logs',
    settings: 'Settings',
    data: 'Data',
  } satisfies Record<Category, string>,
  objectKind: {
    file: 'File',
    directory: 'Folder',
    symlink: 'Link',
    other: 'Other',
  } satisfies Record<ObjectKind, string>,
  entries: (count: number) => n(count, '1 entry', '{n} entries'),

  skip: {
    missing: 'It is no longer there.',
    stale: 'It is not what was recorded. Something changed it.',
    'is-symlink': 'It is a link.',
    'symlink-in-path': 'A folder on the way to it is a link.',
    'cross-volume': 'It is on another volume.',
    'crosses-mount': 'It holds a mount point.',
    'destination-exists': 'Something is already at the original place. The item stays in the recovery folder.',
    'parent-missing': 'The folder it was in no longer exists.',
    'hard-linked': 'It has hard links.',
    'unsupported-kind': 'It is not a file or a folder.',
    'too-large': 'It is too large to check.',
    'inside-recovery': 'It lies inside the recovery folder.',
    'permission-denied': 'SpiderCleaner has no permission for it.',
    unsupported: 'This system does not support the step, or it holds a name that cannot be handled safely.',
    'in-use': 'A program in it is running, or one of its files is in use. Close the program and try again.',
    'changed-during-move': 'It changed while it was moved. It was put back.',
    interrupted: 'The job was interrupted before this step.',
    cancelled: 'The job was cancelled before this step.',
  } satisfies Record<SkipReason, string>,

  leftovers: {
    removedHeading: 'Uninstalled applications',
    verifiedOn: (date: string) => `Verified removed on ${date}`,
    cannotScan: 'Leftovers can be looked for only until SpiderCleaner is closed after the uninstall.',
    empty: 'Nothing has been uninstalled yet. Leftovers are looked for after a verified removal.',
    emptyHeading: 'No verified removal yet',
    choose: 'Choose an uninstalled application to look for what it left behind.',
    chooseHeading: 'No application chosen',
    scanning: 'Looking for leftovers',
    none: 'No leftovers were found in the places SpiderCleaner checks.',
    noneHeading: 'No leftovers found',
    outsideHeading: 'Still there, and not touched by SpiderCleaner',
    outside: (path: string) => `Still there: ${path}`,
    outsideReason: {
      'needs-administrator':
        'This folder is for all users of the computer. Changing it needs administrator rights, and SpiderCleaner never asks for them. You can remove it yourself if you do not need it.',
      'other-location':
        'This folder lies outside the places SpiderCleaner works in, so it is only named here. You can remove it yourself if you do not need it.',
    } satisfies Record<OutsideReason, string>,
    unreadable: (path: string) =>
      `Could not be read: ${path}. SpiderCleaner does not know whether leftovers are there.`,
    unreadableHeading: 'Not every place could be read',
    shownOnly: 'Leftovers are only shown on this system. They cannot be moved.',
    scanHeading: (name: string) => `Leftovers of ${name}`,
    scanAgain: 'Look again',
    installedAgain: 'The application is installed again. Nothing is offered.',
    group: {
      transient: 'Verified: caches and logs',
      appData: 'Verified: settings and data',
      uncertain: 'Uncertain',
      protected: 'Protected',
    },
    appDataNote:
      'These are your settings and data of the application. Choose them only if you do not want them back.',
    uncertainNote: 'These may belong to the application, but that is not proven. They cannot be chosen.',
    protectedNote: 'Something speaks against touching these. They cannot be chosen.',
    selectLabel: (path: string) => `Choose ${path}`,
    why: {
      verified: 'The name is exactly the identifier of the application, in a folder only that application uses.',
      installFolder:
        'The application named this folder as the one it was installed in, and no installed program names it now.',
      knownName:
        'The folder is named like the application or its publisher. A name alone proves nothing, so it cannot be chosen.',
      supporting: 'The name is close to the application\u2019s identifier but not exactly it.',
      weak: 'Only a part of the name matches the application.',
      none: 'Nothing ties it to the application.',
      incomplete: 'It could not be inspected completely.',
    },
    contradiction: {
      'other-owner': 'Another installed application may use it, or it is not proven to belong to this one alone.',
      'shared-container': 'It is in a folder that several applications share.',
      'protected-location': 'It is in a place SpiderCleaner never touches.',
      'ambiguous-scope': 'It is not clear whether it belongs to this user or to all users.',
      'link-or-mount': 'It is a link or holds a mount point.',
      'personal-or-credential-data': 'It may hold personal data or passwords.',
      managed: 'It is managed by an organisation or by the system.',
    } satisfies Record<Contradiction, string>,
    chosen: (count: number, size: string) => n(count, `1 chosen, ${size}`, `{n} chosen, ${size}`),
    noneChosen: 'Nothing chosen',
    move: 'Move to recovery folder...',
    moveNote: 'Nothing is deleted. You can put it back from Recovery.',
    result: {
      heading: {
        completed: 'Moved to the recovery folder',
        partial: 'Partly moved',
        failed: 'Nothing was moved',
        skipped: 'Nothing was moved',
        cancelled: 'Cancelled',
        interrupted: 'Interrupted',
      } satisfies Record<JobOutcome, string>,
      moved: (done: number, total: number) => `${done} of ${total} moved`,
      openRecovery: 'Open Recovery',
    },
  },

  action: {
    kind: {
      'native-uninstall': 'Uninstall',
      quarantine: 'Move to recovery folder',
      restore: 'Restore',
      purge: 'Delete for good',
    } satisfies Record<ActionKind, string>,
    outcome: {
      done: 'Done',
      skipped: 'Skipped',
      'rolled-back': 'Put back',
      failed: 'Failed',
      cancelled: 'Cancelled',
    } satisfies Record<ActionOutcome, string>,
    needsAttention: 'Moved, but something is not as expected. It needs attention in Recovery.',
    changedInRecovery: 'Put back. Its content changed while it was in the recovery folder.',
    purgeStale: 'Not deleted. The content is not what was moved in.',
    unknownPath: 'An item of the recovery folder',
  },

  recovery: {
    header: (count: number, size: string) =>
      n(
        count,
        `1 item, ${size}. Space is freed only when an item is deleted for good.`,
        `{n} items, ${size}. Space is freed only when an item is deleted for good.`,
      ),
    empty: 'The recovery folder is empty.',
    emptyHeading: 'Nothing in recovery',
    tableLabel: 'Items in the recovery folder',
    col: {
      place: 'Original place',
      app: 'Application',
      category: 'Category',
      size: 'Size',
      moved: 'Moved on',
      state: 'State',
    },
    selectLabel: (path: string) => `Choose ${path}`,
    selectAll: 'Choose all items that can be chosen',
    restore: 'Restore...',
    purge: 'Delete for good...',
    purgeChanged: 'Delete changed content...',
    chosen: (count: number) => n(count, '1 chosen', '{n} chosen'),
    noneChosen: 'Nothing chosen',
    mixedHint: 'Choose only items of one kind to see what can be done with them.',
    tooManyToDelete: (most: number) =>
      `At most ${most} items can be deleted at a time, so that the confirmation names each one. Choose fewer.`,
    chooseColumn: 'Choose',
    state: {
      attention: 'Needs attention',
      unfinished: 'Unfinished',
    },
    stateLabel: {
      intended: 'Unfinished',
      moved: 'Unfinished',
      committed: 'In the recovery folder',
      skipped: 'Skipped',
      'rolled-back': 'Put back',
      'restore-intended': 'Unfinished',
      restored: 'Restored',
      'purge-intended': 'Unfinished',
      purged: 'Deleted',
      'needs-attention': 'Needs attention',
    } satisfies Record<EntryState, string>,
    attentionNote: 'Something is not as the journal says. SpiderCleaner does nothing with this item by itself.',
    unfinishedNote: 'Another process is in the middle of a job with this item. It cannot be chosen now.',
    attentionCount: (count: number) => n(count, '1 item needs attention', '{n} items need attention'),
    orphans: (count: number) =>
      n(
        count,
        '1 entry in the recovery folder is not an item SpiderCleaner knows. It is left alone.',
        '{n} entries in the recovery folder are not items SpiderCleaner knows. They are left alone.',
      ),
    manifests: 'This list was read from the item folders, because the journal is damaged. Nothing can be done with it.',
    unreadable: (count: number) =>
      n(count, '1 item folder could not be read.', '{n} item folders could not be read.'),
    rebuilt: {
      heading: 'A new journal was started',
      keptAs: (name: string) => `The damaged journal was kept as ${name}.`,
      adopted: (count: number) =>
        n(count, '1 item was taken into the new journal.', '{n} items were taken into the new journal.'),
      orphans: (count: number) => n(count, '1 folder was left alone.', '{n} folders were left alone.'),
    },
    changed: {
      heading: 'Changed content',
      movedIn: 'Moved in',
      now: 'There now',
      nothing: 'Nothing is there now',
    },
    result: {
      restore: {
        completed: 'Put back',
        partial: 'Partly put back',
        failed: 'Nothing was put back',
        skipped: 'Nothing was put back',
        cancelled: 'Cancelled',
        interrupted: 'Interrupted',
      } satisfies Record<JobOutcome, string>,
      purge: {
        completed: 'Deleted for good',
        partial: 'Partly deleted',
        failed: 'Nothing was deleted',
        skipped: 'Nothing was deleted',
        cancelled: 'Cancelled',
        interrupted: 'Interrupted',
      } satisfies Record<JobOutcome, string>,
      restored: (done: number, total: number) => `${done} of ${total} put back`,
      purged: (done: number, total: number) => `${done} of ${total} deleted`,
      reviewChanged: 'Review changed content...',
    },
  },

  history: {
    empty: 'Nothing has been done yet.',
    emptyHeading: 'No history',
    tableLabel: 'What SpiderCleaner did',
    col: { time: 'Time', kind: 'Job', app: 'Application', outcome: 'Outcome' },
    noApp: 'Several or none',
    showActions: (kind: string, time: string) => `Show the steps of ${kind}, ${time}`,
    noActions: 'This job has no steps.',
    stepsColumn: 'Steps',
    actionCol: { index: 'Step', action: 'Action', item: 'Item', result: 'Result', reason: 'Reason' },
    actionsLabel: 'Steps of the job',
    reason: {
      'needs-attention': 'Needs attention in Recovery.',
      'changed-in-recovery': 'Put back. Its content changed while it was in the recovery folder.',
    } as Record<string, string>,
  },

  settings: {
    appearance: 'Appearance',
    appearanceOption: {
      system: 'System',
      light: 'Light',
      dark: 'Dark',
    } satisfies Record<Appearance, string>,
    automaticUpdates: 'Automatic updates',
    automaticUpdatesOn:
      'SpiderCleaner checks once a day and downloads a new version in the background. It never restarts by itself.',
    automaticUpdatesOff: 'SpiderCleaner looks for a new version only when you ask.',
    checkForUpdates: 'Check for updates',
    check: 'Check now',
    download: 'Download',
    restart: 'Restart to update',
    update: {
      unsupported: 'Updates are off in a development build.',
      never: 'Not checked yet',
      lastChecked: (date: string) => `Last checked ${date}`,
      checking: 'Checking',
      upToDate: (date: string) => `Up to date. Checked ${date}`,
      available: (version: string) => `Version ${version} is available`,
      downloading: (version: string) => `Downloading version ${version}`,
      downloadingOf: (version: string, done: string, total: string) =>
        `Downloading version ${version}, ${done} of ${total}`,
      ready: (version: string) => `Version ${version} is ready`,
      failed: {
        check: 'Could not check for updates.',
        download: 'Could not download the update.',
        install: 'Could not install the update.',
      } satisfies Record<UpdateStep, string>,
      restartRefused: 'A job is still running. Wait for it or cancel it first.',
    },
    resetSample: 'Reset sample data',
    resetSampleDetail: 'Replaces the made-up applications, the recovery folder and the history by a fresh set.',
    reset: 'Reset...',
    resetDone: 'The sample data was reset.',
    resetDeclined: 'Not reset. Nothing was changed.',
    playRestart: 'Play a restart of the sample system',
    playRestartDetail: 'Finishes the uninstall of a sample application that said it needs a restart.',
    play: 'Play restart',
    restartPlayed: (count: number) =>
      count === 0
        ? 'The restart was played. No application was waiting for it.'
        : n(count, 'The restart was played. 1 application was removed.', 'The restart was played. {n} applications were removed.'),
    sandboxPath: 'Test folder',
    about: 'About SpiderCleaner',
  },

  about: {
    title: 'About SpiderCleaner',
    version: (version: string) => `Version ${version}`,
    copyVersion: (version: string) => `Version ${version}. Copy the version number`,
    versionCopied: 'Version copied',
    developedBy: 'Developed by Fahed Alhammadi',
    section: { support: 'Support', project: 'Project', legal: 'Legal' },
    link: {
      help: 'Help and documentation',
      feedback: 'Send feedback',
      website: 'Official website',
      source: 'Source code',
      privacy: 'Privacy policy',
      releases: 'All releases',
    } satisfies Record<LinkId, string>,
    document: {
      license: 'Software license',
      'whats-new': 'What\u2019s new',
      'third-party': 'Third-party licenses',
    } satisfies Record<DocumentId, string>,
    footer: (year: number) => `\u00a9 ${year} Fahed Alhammadi`,
    backToSettings: 'Settings',
    backToAbout: 'About',
  },
}
