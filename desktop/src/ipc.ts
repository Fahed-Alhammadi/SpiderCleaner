/**
 * The contract between the window and the Rust side: every command, every event and every JSON shape.
 *
 * The same shapes are in `src-tauri/src/dto.rs`. The files in `contract/` are JSON that both sides test against:
 * `commands.json` (names), `enums.json` (every list of values) and one file of named cases per group of shapes.
 * The design is in `docs/architecture.md`, section 12. Change all of them together.
 *
 * Rules that hold for every call:
 * - The window sends IDs and its own choices, never a plan, a scan, a path, a command or an address. Rust acts
 *   only on its own copies.
 * - Every answer is JSON, but one: `appIcon` gets the bytes of a picture.
 * - `appIcon`, `appSize` and `appData` only read, and a thing they cannot say is an answer, not a refusal.
 * - A step that changes something is confirmed in a native dialog that Rust opens (`runPlan`, `rebuildJournal`,
 *   `resetSampleData`). The window cannot answer that dialog.
 * - A refused call rejects with an `IpcError`. Use `isIpcError` and decide from `code`, never from `message`.
 * - Times are milliseconds since 1970. Sizes are bytes. IDs are 32 lowercase hex digits.
 */
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

// ---- Names -------------------------------------------------------------------------------------------------------

/** Every command, in the order of `contract/commands.json`, `build.rs` and `capabilities/main.json`. */
export const COMMANDS = [
  'app_state',
  'refresh_state',
  'list_apps',
  'list_removals',
  'list_recovery',
  'list_history',
  'app_detail',
  'app_icon',
  'app_size',
  'app_data',
  'plan_uninstall',
  'scan_leftovers',
  'plan_cleanup',
  'plan_restore',
  'plan_purge',
  'plan_purge_changed',
  'discard_plan',
  'run_plan',
  'cancel_job',
  'rebuild_journal',
  'reset_sample_data',
  'sample_play_restart',
  'get_settings',
  'set_settings',
  'about_info',
  'about_document',
  'open_link',
  'open_settings',
  'update_state',
  'update_check',
  'update_download',
  'update_restart',
] as const
export type Command = (typeof COMMANDS)[number]

/** The events Rust sends to the main window. The window sends none. */
export const EVENTS = ['app-state', 'job-progress', 'update-state', 'navigate'] as const
export type EventName = (typeof EVENTS)[number]

// ---- Lists of values (the same lists are in `contract/enums.json`) -------------------------------------------------

export const PLATFORMS = ['macos', 'linux', 'windows'] as const
export type Platform = (typeof PLATFORMS)[number]

export const INSTALL_SOURCES = [
  'app-bundle',
  'pkg-receipt',
  'homebrew',
  'deb',
  'flatpak',
  'snap',
  'msi',
  'uninstall-entry',
  'msix',
] as const
export type InstallSource = (typeof INSTALL_SOURCES)[number]

export const SCOPES = ['current-user', 'machine'] as const
export type Scope = (typeof SCOPES)[number]

/**
 * For whom an application is installed, where the system's own records say something else than the place of
 * its entry (`scope`). Only Windows sets it: Windows Installer writes the entry of a product for one user
 * into the list of the machine, so such an entry has the scope `machine`.
 */
export const INSTALLED_FOR = ['this-user', 'not-this-user'] as const
export type InstalledFor = (typeof INSTALLED_FOR)[number]

/** Why an application is not offered for uninstalling. */
export const BLOCK_REASONS = [
  'self-or-runtime',
  'system-component',
  'security-product',
  'needs-admin',
  'unsupported-source',
  'running',
] as const
export type BlockReason = (typeof BLOCK_REASONS)[number]

export const CATEGORIES = ['cache', 'logs', 'settings', 'data'] as const
export type Category = (typeof CATEGORIES)[number]

/** The class of a leftover. Only the two verified ones can be chosen. */
export const CLASSIFICATIONS = ['protected', 'verified-transient', 'verified-app-data', 'uncertain', 'unknown'] as const
export type Classification = (typeof CLASSIFICATIONS)[number]

export const IDENTITY_PROOFS = ['authoritative', 'supporting', 'weak', 'none'] as const
export type IdentityProof = (typeof IDENTITY_PROOFS)[number]

export const ROOT_KINDS = ['dedicated-transient', 'dedicated-app-data', 'other'] as const
export type RootKind = (typeof ROOT_KINDS)[number]

/** A fact that speaks against touching a leftover. One is enough to protect it. */
export const CONTRADICTIONS = [
  'other-owner',
  'shared-container',
  'protected-location',
  'ambiguous-scope',
  'link-or-mount',
  'personal-or-credential-data',
  'managed',
] as const
export type Contradiction = (typeof CONTRADICTIONS)[number]

export const OBJECT_KINDS = ['file', 'directory', 'symlink', 'other'] as const
export type ObjectKind = (typeof OBJECT_KINDS)[number]

/** The row of the exact-identifier table that found a leftover. */
export const PLACE_IDS = [
  'mac-caches',
  'mac-http-storages',
  'mac-web-kit',
  'mac-logs',
  'mac-preferences',
  'mac-saved-state',
  'mac-containers',
  'mac-application-support',
  'flatpak-app-data',
  'win-install-folder',
  'win-roaming-app-data',
  'win-local-app-data',
] as const
export type PlaceId = (typeof PLACE_IDS)[number]

/** Why a folder that stayed behind is only named and can never be chosen (Windows). */
export const OUTSIDE_REASONS = ['needs-administrator', 'other-location'] as const
export type OutsideReason = (typeof OUTSIDE_REASONS)[number]

/** Why one object was left where it is. */
export const SKIP_REASONS = [
  'missing',
  'stale',
  'is-symlink',
  'symlink-in-path',
  'cross-volume',
  'crosses-mount',
  'destination-exists',
  'parent-missing',
  'hard-linked',
  'unsupported-kind',
  'too-large',
  'inside-recovery',
  'permission-denied',
  'unsupported',
  'in-use',
  'changed-during-move',
  'interrupted',
  'cancelled',
] as const
export type SkipReason = (typeof SKIP_REASONS)[number]

/** Why an uninstall is not verified. */
export const NOT_REMOVED = ['native-failed', 'cancelled', 'needs-restart', 'still-installed', 'inventory-incomplete'] as const
export type NotRemoved = (typeof NOT_REMOVED)[number]

export const PLAN_KINDS = ['uninstall', 'cleanup', 'restore', 'purge'] as const
export type PlanKind = (typeof PLAN_KINDS)[number]

export const PLAN_STATES = ['ready', 'executing', 'finished', 'expired', 'discarded'] as const
export type PlanState = (typeof PLAN_STATES)[number]

export const JOB_KINDS = ['uninstall', 'cleanup', 'restore', 'purge', 'reconcile'] as const
export type JobKind = (typeof JOB_KINDS)[number]

export const JOB_STATES = ['running', 'cancel-requested', 'finished'] as const
export type JobState = (typeof JOB_STATES)[number]

/** How a job ended. Only `completed` is a success. */
/** `skipped`: nothing was done and nothing went wrong, every action was skipped with its reason. */
export const JOB_OUTCOMES = ['completed', 'partial', 'failed', 'skipped', 'cancelled', 'interrupted'] as const
export type JobOutcome = (typeof JOB_OUTCOMES)[number]

export const STAGES = ['preflight', 'native-uninstall', 'verify', 'quarantine', 'restore', 'purge'] as const
export type Stage = (typeof STAGES)[number]

export const ACTION_KINDS = ['native-uninstall', 'quarantine', 'restore', 'purge'] as const
export type ActionKind = (typeof ACTION_KINDS)[number]

export const ACTION_OUTCOMES = ['done', 'skipped', 'rolled-back', 'failed', 'cancelled'] as const
export type ActionOutcome = (typeof ACTION_OUTCOMES)[number]

/** The state of one item of the recovery folder. `committed` is the normal one: it can be restored or purged. */
export const ENTRY_STATES = [
  'intended',
  'moved',
  'committed',
  'skipped',
  'rolled-back',
  'restore-intended',
  'restored',
  'purge-intended',
  'purged',
  'needs-attention',
] as const
export type EntryState = (typeof ENTRY_STATES)[number]

/** Why there is no engine in this window. */
export const UNAVAILABLE_REASONS = ['no-adapter', 'sample-unsupported', 'sample-damaged', 'home-not-local', 'disk-full', 'open-failed'] as const
export type UnavailableReason = (typeof UNAVAILABLE_REASONS)[number]

/**
 * Why an application of a real system is listed and cannot be uninstalled from here. One more reason is not
 * in this list because it is not a plain text: `{ denied: BlockReason }`, for SpiderCleaner itself, system
 * components and security products.
 */
export const READ_ONLY_REASONS = [
  'app-store',
  'not-owned-by-user',
  'installed-by-package',
  'homebrew',
  'system-extension',
  'duplicate',
  'snap',
  'flatpak-system-wide',
  'essential-package',
  'held-package',
  'would-remove-others',
  'msix',
  'no-uninstaller',
  'unsafe-uninstall-command',
  'elevated-process',
  'not-installed-for-this-user',
  'running',
] as const
export type ReadOnlyReason = (typeof READ_ONLY_REASONS)[number] | { denied: BlockReason }

/** The system's own way to uninstall, one per kind of application this version offers. */
export const UNINSTALL_METHODS = ['mac-trash', 'apt-remove', 'flatpak-user', 'windows-uninstaller', 'windows-msi'] as const
export type UninstallMethod = (typeof UNINSTALL_METHODS)[number]

/** Whether the system will ask for a password or a confirmation of its own during an uninstall. */
export const ELEVATIONS = ['none', 'system-prompt', 'uninstaller-may-ask'] as const
export type Elevation = (typeof ELEVATIONS)[number]

/** A permission of the system that SpiderCleaner does not have. `openSettings` opens its page (macOS). */
export const ACCESS_GAPS = ['mac-app-management', 'mac-full-disk-access'] as const
export type AccessGap = (typeof ACCESS_GAPS)[number]

/** Where a menu item of the app's menu bar leads. */
/** What `app_data` could say about the data an installed application keeps. */
export const DATA_STATES = ['measured', 'unsupported', 'busy', 'gone'] as const
export type DataState = (typeof DATA_STATES)[number]

export const NAV_TARGETS = ['settings', 'about'] as const
export type NavTarget = (typeof NAV_TARGETS)[number]

export const APPEARANCES = ['system', 'light', 'dark'] as const
export type Appearance = (typeof APPEARANCES)[number]

/** A place outside the app. Rust knows the address, the window only names the link. */
export const LINK_IDS = ['help', 'feedback', 'website', 'source', 'privacy', 'releases'] as const
export type LinkId = (typeof LINK_IDS)[number]

/** A text that is bundled with the app and readable offline. */
export const DOCUMENT_IDS = ['license', 'whats-new', 'third-party'] as const
export type DocumentId = (typeof DOCUMENT_IDS)[number]

export const UPDATE_STEPS = ['check', 'download', 'install'] as const
export type UpdateStep = (typeof UPDATE_STEPS)[number]

export const UPDATE_UNSUPPORTED_REASONS = ['development-build'] as const
export type UpdateUnsupportedReason = (typeof UPDATE_UNSUPPORTED_REASONS)[number]

export const ERROR_CODES = [
  'unavailable',
  'busy',
  'job-running',
  'journal-damaged',
  'unknown-plan',
  'plan-expired',
  'plan-not-ready',
  'plan-invalid',
  'unknown-app',
  'blocked',
  'not-removed',
  'removal-not-on-hand',
  'unknown-scan',
  'unknown-candidate',
  'not-selectable',
  'nothing-selected',
  'unknown-item',
  'item-not-ready',
  'not-changed',
  'too-many-items',
  'wrong-root',
  'permission-needed',
  'preview-changed',
  'not-prepared',
  'system-failed',
  'bad-argument',
  'sample-only',
  'update-unavailable',
  'update-not-ready',
  'link-unavailable',
  'document-unavailable',
  'disk-full',
  'storage',
  'internal',
] as const
export type ErrorCode = (typeof ERROR_CODES)[number]

/**
 * How many items one "Delete for good" takes. The native dialog names every item it deletes, so Rust refuses a
 * longer list with `too-many-items` (its detail is this number). The window lets the person choose no more.
 */
export const MAX_PURGE_ITEMS = 12

// ---- Small values --------------------------------------------------------------------------------------------------

/** 32 lowercase hex digits. */
export type PlanId = string
export type JobId = string
export type ItemId = string
export type ScanId = string
export type CandidateId = string
/** 64 lowercase hex digits. Shown shortened, for support. Never sent back. */
export type PlanDigest = string
/** A path below the root, one name per entry. For keys and sorting. Show `displayPath` to people. */
export type RelPath = string[]

/** What names one installed application. The only object the window sends back as it got it. */
export interface AppKey {
  source: InstallSource
  scope: Scope
  /** The system's own identifier, for example `com.example.lumavane.notes`. */
  id: string
}

/** An application as Rust knows it by name. `name` is null when no record of it is left. */
export interface AppLabel {
  key: AppKey
  name: string | null
  version: string | null
}

/** A refused call. Every command rejects with this shape and nothing else. */
export interface IpcError {
  code: ErrorCode
  /** Plain English for a log. Do not show it and do not decide from it. */
  message: string
  /**
   * What the code is about, as one of the values above: the plan state for `plan-not-ready`, the reason for
   * `blocked` and `not-removed`, the item state for `item-not-ready`, the line for `journal-damaged`, the most
   * items for `too-many-items`, the missing permission (`AccessGap`) for `permission-needed`. Null otherwise.
   */
  detail: string | null
}

export function isIpcError(value: unknown): value is IpcError {
  if (typeof value !== 'object' || value === null) return false
  const v = value as Record<string, unknown>
  return typeof v.code === 'string' && typeof v.message === 'string' && (ERROR_CODES as readonly string[]).includes(v.code)
}

// ---- The build and the state of the app ----------------------------------------------------------------------------

/** What the last look at the data folder found and did. */
export interface StartupView {
  /** Jobs and plans of a process that died. They were closed as `interrupted`. */
  interruptedJobs: number
  interruptedPlans: number
  /** Items of the recovery folder that were brought to a known state. */
  changedItems: number
  needsAttention: ItemId[]
  /** Names in the recovery folder that nothing accounts for. They are left alone. */
  orphans: string[]
  /** Items found with their manifest but without a journal entry, taken back into the journal. */
  adopted: ItemId[]
  expiredPlans: number
  indexRebuilt: boolean
  /** Set after `rebuildJournal`: the damaged journal was kept under this name. */
  journalRebuilt: { line: number; keptAs: string } | null
}

export type EngineState =
  | {
      /** The engine runs on made-up applications in a test folder. Nothing on this computer is changed. */
      mode: 'sample'
      /** The system the made-up applications are for. */
      platform: Platform
      /** Another process holds the lock of the data folder. This window only reads. */
      readOnly: boolean
      /** The first damaged line of the recovery journal, or null. While set, every job is refused. */
      journalDamaged: number | null
      /** Where the test folder is. For the Settings screen of a development build. */
      sandboxPath: string
      report: StartupView
    }
  | {
      /**
       * The engine runs on this computer: the real applications and the user's own folders. Only a release
       * build under the released identifier. No sample banner, and nothing here is made up.
       */
      mode: 'system'
      platform: Platform
      readOnly: boolean
      journalDamaged: number | null
      /** The user's home folder. `~` in every display path. */
      homePath: string
      report: StartupView
      /** False where leftovers are only shown and cannot be moved (the exact-identifier rule is switched off). */
      cleanupAvailable: boolean
    }
  | {
      /** There is no engine. Every list and every plan command rejects with `unavailable`. */
      mode: 'unavailable'
      reason: UnavailableReason
      /** True when `resetSampleData` can help: a development build whose test folder cannot be used. */
      canResetSample: boolean
    }

/** The one job this app is running. */
export interface RunningJob {
  plan: PlanId
  kind: JobKind
  /** Null until the engine has started the job. */
  job: JobId | null
  stage: Stage | null
  /** Actions that have ended, and how many there are. */
  done: number
  total: number
  cancelRequested: boolean
  startedAtMs: number
}

export interface AppState {
  engine: EngineState
  /**
   * Null when no job runs, also while the native confirmation of a plan is open: the job starts after the yes.
   * While one runs, every plan and run command rejects with `job-running`.
   */
  job: RunningJob | null
}

/** Payload of the `job-progress` event. */
export interface JobProgress {
  job: JobId
  kind: JobKind
  stage: Stage
  done: number
  total: number
}

/** Payload of the `navigate` event: a menu item was chosen ("About SpiderCleaner", "Settings"). */
export interface Navigate {
  to: NavTarget
}

// ---- Applications --------------------------------------------------------------------------------------------------

export interface AppEntry {
  key: AppKey
  name: string
  version: string | null
  publisher: string | null
  /** Empty when the application can be uninstalled. Otherwise it is listed and cannot be chosen. */
  blockers: BlockReason[]
  /** Null: installed for whom `key.scope` says. Set where the system's own records name another owner. */
  installedFor: InstalledFor | null
  /**
   * When the system's records say the application was installed or last replaced by an update. Null: not
   * known. For showing and for the order of the list only.
   */
  installed: InstalledWhen | null
}

/**
 * A day without a time or a zone (what Windows records), or an instant in milliseconds since 1970 (macOS,
 * dpkg). The window shows both as a day in this computer's time.
 */
export type InstalledWhen = { kind: 'day'; year: number; month: number; day: number } | { kind: 'at'; ms: number }

export interface AppsView {
  generation: number
  takenAtMs: number
  /** False when a part of the system could not be read. */
  complete: boolean
  /** True when these are made-up applications. The screen must say so. */
  sample: boolean
  apps: AppEntry[]
}

/**
 * What the adapter of a real system says about one application, for its detail panel. In sample mode the
 * made-up system has nothing to add: `readOnly` is empty and the rest is null, and the panel goes by
 * `AppEntry.blockers`.
 */
export interface AppDetail {
  key: AppKey
  /** Why it is listed and cannot be uninstalled from here. Empty: it can, with `method`. */
  readOnly: ReadOnlyReason[]
  method: UninstallMethod | null
  /** Where it is installed, as a text to show. Never sent back. */
  location: string | null
}

/**
 * How large one application is, as its system says or as its files add up. The answer of `appSize`.
 * `bytes` null: not known. The window writes a dash then, never zero.
 * `complete` false: `bytes` is a lower bound ("more than"). True when the size is not known.
 */
export interface AppSizeView {
  bytes: number | null
  complete: boolean
}

/** One folder or file an installed application keeps under its exact identifier. A text to show, never sent back. */
export interface DataPlaceView {
  displayPath: string
  /** Null: it is there and was not measured. */
  bytes: number | null
  entries: number | null
}

/**
 * "Data it keeps": the answer of `appData`. For showing only. Nothing in it can be chosen, planned or moved.
 * - `measured`: `places` is what was found, in the engine's order. It may be empty.
 * - `unsupported`: no folder can provably belong to this kind of application (a Windows program, a Linux
 *   package, a Homebrew cask).
 * - `busy`: a job runs, or the same application is being measured. Nothing was read.
 * - `gone`: the application is not listed any more.
 * `places` is empty unless `state` is `measured`. `totalBytes` adds up the known sizes; with `complete`
 * false it is a lower bound ("more than").
 */
export interface AppDataView {
  state: DataState
  places: DataPlaceView[]
  totalBytes: number
  complete: boolean
}

/** What the person chose for one uninstall, besides the application. */
export interface UninstallChoice {
  /** Linux, apt: also remove the package's settings for the whole system. */
  removeSystemSettings: boolean
}

/**
 * What an uninstall on a real system will do, worked out by Rust right before the confirmation. The native
 * dialog is written from Rust's own copy. This one is for showing only.
 */
export interface UninstallPreview {
  app: AppKey
  method: UninstallMethod
  options: UninstallChoice
  /** Everything the system says it will remove, by its native name. */
  removes: string[]
  elevation: Elevation
  /** Null: installed for whom `app.scope` says. The native dialog names what is set here. */
  installedFor: InstalledFor | null
  /** Windows: the program that will be started, with its arguments, as one line. Null elsewhere. */
  command: string | null
}

/** An application whose removal was verified. */
export interface RemovedApp {
  /** The uninstall job. It names the removal in `scanLeftovers`. */
  job: JobId
  app: AppKey
  name: string
  version: string | null
  verifiedAtMs: number
  /** True only while the app still holds the proof of removal: until it is closed. */
  canScan: boolean
}

export interface RemovalsView {
  /** Newest first. */
  removed: RemovedApp[]
}

// ---- Leftovers -----------------------------------------------------------------------------------------------------

/** Everything the rule looked at for one leftover. For the "why" line. */
export interface Evidence {
  inspectionComplete: boolean
  identity: IdentityProof
  root: RootKind
  contradictions: Contradiction[]
}

export interface CandidateView {
  id: CandidateId
  place: PlaceId | null
  path: RelPath
  displayPath: string
  kind: ObjectKind
  category: Category
  class: Classification
  evidence: Evidence
  /** Decided by Rust. A candidate that is not selectable is shown and can never be chosen. */
  selectable: boolean
  /** True only for a selectable, verified cache. */
  preselected: boolean
  /** Why it cannot be moved although it belongs to the application, or null. */
  blocked: SkipReason | null
  /** Null when the object could not be measured. */
  bytes: number | null
  entries: number | null
}

export interface ScanView {
  id: ScanId
  /** The uninstall job whose proof of removal the scan was made with. */
  removal: JobId
  app: AppLabel
  takenAtMs: number
  /** Sorted by category, then by path. */
  candidates: CandidateView[]
  /**
   * Places that are there and could not be read. While this is not empty, never say that no leftovers were
   * found: what these places hold is not known.
   */
  unreadable: { place: PlaceId; displayPath: string }[]
  /** The permission that would let these places be read, where the system has one. */
  accessGap: AccessGap | null
  /**
   * Folders the application named as its own that are still there and lie outside the places SpiderCleaner works
   * in (Windows: Program Files, another drive). They are only named: none is a candidate. While this is not empty,
   * never say that no leftovers were found.
   */
  outside: { displayPath: string; reason: OutsideReason }[]
  /** False where leftovers are only shown: nothing is selectable and no plan can be made. */
  cleanupAvailable: boolean
}

// ---- Plans ---------------------------------------------------------------------------------------------------------

/** What lies in an item folder now. `null` where it is used means: nothing. */
export interface FoundObject {
  kind: ObjectKind
  bytes: number
  entries: number
}

export type PurgeContentView = { is: 'as-recorded' } | { is: 'changed'; found: FoundObject | null }

export type PlanActionView =
  | { type: 'native-uninstall'; app: AppKey; name: string | null; version: string | null }
  | {
      type: 'quarantine'
      item: ItemId
      path: RelPath
      displayPath: string
      kind: ObjectKind
      category: Category
      class: Classification
      bytes: number
      entries: number
    }
  | { type: 'restore'; item: ItemId; to: RelPath; displayPath: string; kind: ObjectKind; bytes: number; entries: number }
  | {
      type: 'purge'
      item: ItemId
      /** Where the object was before it was moved. */
      original: RelPath
      displayPath: string
      kind: ObjectKind
      /** The object as it was moved in. */
      bytes: number
      entries: number
      content: PurgeContentView
    }

/**
 * A stored plan, for the review in the window. It is a view: Rust runs its own copy.
 * A plan can be started once, before `expiresAtMs` (five minutes after it was made).
 */
export interface PlanView {
  id: PlanId
  kind: PlanKind
  digest: PlanDigest
  createdAtMs: number
  expiresAtMs: number
  app: AppLabel | null
  actions: PlanActionView[]
  /** The sum over the actions. Zero for an uninstall. */
  bytes: number
  /** For an uninstall on a real system: what it will do. Null otherwise. */
  preview: UninstallPreview | null
}

// ---- Results -------------------------------------------------------------------------------------------------------

/** What the system's uninstaller said. It is a claim: only `verifiedRemoved` says the application is gone. */
export type NativeOutcome =
  | { outcome: 'succeeded' }
  | { outcome: 'failed'; exitCode: number | null; message: string }
  | { outcome: 'cancelled' }
  | { outcome: 'needs-restart' }

/** Why an action did not do what the plan said. */
export type Reason =
  | { kind: 'skip'; code: SkipReason }
  | { kind: 'not-removed'; code: NotRemoved }
  | { kind: 'blocked'; code: BlockReason }
  | { kind: 'needs-attention' }
  /** A restore that was done. The content is not what was moved in: something changed it in the recovery folder. */
  | { kind: 'changed-in-recovery' }

export interface ActionResult {
  index: number
  action: ActionKind
  item: ItemId | null
  path: RelPath | null
  displayPath: string | null
  result: ActionOutcome
  reason: Reason | null
}

export interface UninstallResult {
  job: JobId
  plan: PlanId
  outcome: JobOutcome
  app: AppLabel
  /** Null when the uninstaller did not run. */
  native: NativeOutcome | null
  /** True only when a new list of applications, read after the uninstall, no longer holds the application. */
  verifiedRemoved: boolean
  verifiedAtMs: number | null
  /** Why the removal is not verified. Null when it is. */
  reason: Reason | null
}

export interface ActionsResult {
  job: JobId
  plan: PlanId
  outcome: JobOutcome
  /** One per action of the plan, in the plan's order. */
  actions: ActionResult[]
  /** How many actions were done. */
  done: number
  /** The bytes of the objects that were moved, put back or deleted. */
  bytes: number
  /** Every item of the recovery folder that needs a person, also from earlier jobs. */
  needsAttention: ItemId[]
}

export type JobResult =
  | ({ kind: 'uninstall' } & UninstallResult)
  | ({ kind: 'cleanup' } & ActionsResult)
  | ({ kind: 'restore' } & ActionsResult)
  | ({ kind: 'purge' } & ActionsResult)

/** The answer of `runPlan`. `declined`: the person closed the native dialog, the plan is discarded. */
export type RunOutcome = { status: 'declined'; plan: PlanId } | { status: 'finished'; result: JobResult }

/** The answer of `rebuildJournal` and `resetSampleData`. */
export type ConfirmedState = { status: 'declined' } | { status: 'done'; state: AppState }

// ---- Recovery and history ------------------------------------------------------------------------------------------

export interface RecoveryEntry {
  item: ItemId
  state: EntryState
  app: AppKey
  /** From the record of removed applications. Null when there is none. */
  appName: string | null
  category: Category
  original: RelPath
  displayPath: string
  kind: ObjectKind
  /** The object as it was moved in. */
  bytes: number
  entries: number
  quarantinedAtMs: number
  plan: PlanId
}

export interface RecoveryView {
  /** `manifests`: the journal is damaged, the list was read from the item folders. Nothing can be done with it. */
  source: 'journal' | 'manifests'
  /** Only what lies in the recovery folder now. Newest first. */
  items: RecoveryEntry[]
  /** Item folders without a usable manifest. Only with `manifests`. */
  unreadable: string[]
  /** Names in the recovery folder that nothing accounts for, as of the last look. */
  orphans: string[]
}

export interface HistoryAction {
  index: number
  action: ActionKind
  result: ActionOutcome
  /** A stored text: a skip reason, `needs-attention`, `changed-in-recovery` or a short message of an uninstaller. */
  reason: string | null
  item: ItemId | null
  /** What the step was about. Null for an uninstall and when no record of the place is left. */
  displayPath: string | null
}

export interface HistoryJob {
  id: JobId
  kind: JobKind
  plan: PlanId | null
  state: JobState
  outcome: JobOutcome | null
  startedAtMs: number
  finishedAtMs: number | null
  /**
   * The application the job was for: the one its plan names, or the one all its items belong to. Null for a
   * restore or purge of items of several applications, for `reconcile`, and when no record is left.
   */
  app: AppLabel | null
  actions: HistoryAction[]
}

export interface HistoryView {
  /** Newest first. */
  jobs: HistoryJob[]
}

// ---- Settings and About --------------------------------------------------------------------------------------------

export interface Settings {
  /** On by default. Off: the app looks for a new version only when asked. */
  automaticUpdates: boolean
  appearance: Appearance
}

export type SettingsChange = Partial<Settings>

export interface AboutInfo {
  name: string
  /** The version number only. Read at runtime. */
  version: string
  /** Null: there is no approved tagline. Then the line is left out. */
  tagline: string | null
  licenseName: string
  /** For the footer: `© <year> Fahed Alhammadi`. */
  year: number
  /** The links that have a destination in this build. A row whose link is not here is not shown. */
  links: LinkId[]
  /** The texts that are bundled with this build. A row whose text is not here is not shown. */
  documents: DocumentId[]
}

export interface AboutDocument {
  document: DocumentId
  /** Plain text. Show it as text, never as HTML. */
  text: string
}

// ---- Updates -------------------------------------------------------------------------------------------------------

export type UpdateState =
  /** This build never checks and never installs. */
  | { state: 'unsupported'; reason: UpdateUnsupportedReason }
  | { state: 'idle'; lastCheckedAtMs: number | null }
  | { state: 'checking'; manual: boolean }
  | { state: 'up-to-date'; checkedAtMs: number }
  /** Found by a check the person asked for while automatic updates are off. `updateDownload` goes on. */
  | { state: 'available'; version: string }
  | { state: 'downloading'; version: string; downloadedBytes: number; totalBytes: number | null }
  /** Downloaded and its signature checked. `updateRestart` installs it. The app never restarts by itself. */
  | { state: 'ready'; version: string }
  | { state: 'failed'; step: UpdateStep; lastCheckedAtMs: number | null }

// ---- Icons ---------------------------------------------------------------------------------------------------------

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]

/**
 * The answer of `app_icon` as a picture the window can show. Rust sends the bytes of the file, not JSON, and
 * it has checked them: a PNG by its first eight bytes, anything else is an SVG text. No bytes means "no icon".
 * The bytes arrive as an `ArrayBuffer`. A typed array and a list of numbers are read too, since which one
 * arrives is the choice of the web view's bridge. Anything else is "no icon".
 */
export function iconBlob(answer: unknown): Blob | null {
  let bytes: Uint8Array<ArrayBuffer>
  if (ArrayBuffer.isView(answer)) bytes = new Uint8Array(answer.buffer as ArrayBuffer, answer.byteOffset, answer.byteLength).slice()
  // By its tag, not by `instanceof`: the buffer may come from another realm than this script.
  else if (Object.prototype.toString.call(answer) === '[object ArrayBuffer]') bytes = new Uint8Array(answer as ArrayBuffer)
  else if (Array.isArray(answer) && answer.every((byte) => Number.isInteger(byte) && byte >= 0 && byte <= 255)) bytes = Uint8Array.from(answer as number[])
  else return null
  if (bytes.length === 0) return null
  const png = PNG_SIGNATURE.every((byte, index) => bytes[index] === byte)
  return new Blob([bytes], { type: png ? 'image/png' : 'image/svg+xml' })
}

// ---- Calls ---------------------------------------------------------------------------------------------------------

/**
 * Every call from the window to the Rust side goes through here, so the command names and their types are in
 * one place. Each command must also be listed in `src-tauri/build.rs` and granted in
 * `src-tauri/capabilities/main.json`; a command that is not granted is refused by Tauri.
 */
export const ipc = {
  /** Reads what Rust holds. Changes nothing. */
  appState: (): Promise<AppState> => invoke<AppState>('app_state'),
  /** Takes the lock and brings unfinished work to a known state, as every job does first. "Check again". */
  refreshState: (): Promise<AppState> => invoke<AppState>('refresh_state'),

  listApps: (): Promise<AppsView> => invoke<AppsView>('list_apps'),
  listRemovals: (): Promise<RemovalsView> => invoke<RemovalsView>('list_removals'),
  listRecovery: (): Promise<RecoveryView> => invoke<RecoveryView>('list_recovery'),
  /** `limit`: 1 to 500. */
  listHistory: (limit: number): Promise<HistoryView> => invoke<HistoryView>('list_history', { limit }),

  /** Reads what the adapter says about one application: why it is read-only, how it would be uninstalled. */
  appDetail: (app: AppKey): Promise<AppDetail> => invoke<AppDetail>('app_detail', { app }),
  /**
   * The picture of one application, as the system shows it: a PNG or an SVG file. Null: it has none that could
   * be read. A missing icon is never a refusal. Show it only in an `<img>`, through `URL.createObjectURL`.
   */
  appIcon: (app: AppKey): Promise<Blob | null> => invoke<unknown>('app_icon', { app }).then(iconBlob),
  /**
   * How large one application is. Reads only. Never a refusal for a missing size: `bytes` is null then.
   * Rust keeps the answer until the list is read anew. Ask for one application once at a time: while one
   * measurement runs, a second call for the same application answers "not known" at once.
   */
  appSize: (app: AppKey): Promise<AppSizeView> => invoke<AppSizeView>('app_size', { app }),
  /**
   * What an installed application keeps under its exact identifier, for its details. Reads only, and Rust
   * keeps nothing of it. Never a refusal: see `AppDataView.state`.
   */
  appData: (app: AppKey): Promise<AppDataView> => invoke<AppDataView>('app_data', { app }),

  /**
   * On a real system Rust first works out what the uninstall will do (`PlanView.preview`) and starts nothing
   * later that no longer matches it: `preview-changed` then.
   */
  planUninstall: (app: AppKey, options: UninstallChoice = { removeSystemSettings: false }): Promise<PlanView> =>
    invoke<PlanView>('plan_uninstall', { app, options }),
  /** `removal`: the job of a verified uninstall of this session (`RemovedApp.canScan`). */
  scanLeftovers: (removal: JobId): Promise<ScanView> => invoke<ScanView>('scan_leftovers', { removal }),
  planCleanup: (scan: ScanId, candidates: CandidateId[]): Promise<PlanView> =>
    invoke<PlanView>('plan_cleanup', { scan, candidates }),
  planRestore: (items: ItemId[]): Promise<PlanView> => invoke<PlanView>('plan_restore', { items }),
  /**
   * Deletes for good what is exactly as it was moved in. Changed content is skipped when the plan runs.
   * At most `MAX_PURGE_ITEMS` items, here and in `planPurgeChanged`: `too-many-items` otherwise.
   */
  planPurge: (items: ItemId[]): Promise<PlanView> => invoke<PlanView>('plan_purge', { items }),
  /** For items that need attention and items whose content changed. `not-changed` for any other item. */
  planPurgeChanged: (items: ItemId[]): Promise<PlanView> => invoke<PlanView>('plan_purge_changed', { items }),
  /** Forgets a plan that will not be run: the window calls it when `runPlan` was refused. */
  discardPlan: (plan: PlanId): Promise<null> => invoke<null>('discard_plan', { plan }),

  /**
   * Opens the native confirmation for the plan and, after a yes, runs it. Resolves when the job has ended.
   * Progress comes with the `job-progress` event.
   */
  runPlan: (plan: PlanId): Promise<RunOutcome> => invoke<RunOutcome>('run_plan', { plan }),
  /** Asks the running job to stop between two actions. False when no job runs. */
  cancelJob: (): Promise<boolean> => invoke<boolean>('cancel_job'),
  /** Opens a native confirmation, then sets the damaged journal aside and starts a new one. */
  rebuildJournal: (): Promise<ConfirmedState> => invoke<ConfirmedState>('rebuild_journal'),

  /** Development builds only. Opens a native confirmation, then replaces the test folder by a fresh one. */
  resetSampleData: (): Promise<ConfirmedState> => invoke<ConfirmedState>('reset_sample_data'),
  /** Development builds only. Plays a restart of the made-up system. Resolves to how many applications it removed. */
  samplePlayRestart: (): Promise<number> => invoke<number>('sample_play_restart'),

  getSettings: (): Promise<Settings> => invoke<Settings>('get_settings'),
  setSettings: (change: SettingsChange): Promise<Settings> => invoke<Settings>('set_settings', { change }),
  aboutInfo: (): Promise<AboutInfo> => invoke<AboutInfo>('about_info'),
  aboutDocument: (document: DocumentId): Promise<AboutDocument> => invoke<AboutDocument>('about_document', { document }),
  /** Opens the link in the system's browser. Rust holds the address. */
  openLink: (link: LinkId): Promise<null> => invoke<null>('open_link', { link }),
  /** Opens the page of the system's settings where a missing permission is given. Rust holds the address. */
  openSettings: (gap: AccessGap): Promise<null> => invoke<null>('open_settings', { gap }),

  updateState: (): Promise<UpdateState> => invoke<UpdateState>('update_state'),
  /**
   * "Check for updates". Resolves at once, usually with `checking`: the check goes on in the background and its
   * end comes with the `update-state` event. Do not put the answer into the state: an event may be newer.
   */
  updateCheck: (): Promise<UpdateState> => invoke<UpdateState>('update_check'),
  /** From `available`: starts the download and resolves at once. The rest comes with `update-state`. */
  updateDownload: (): Promise<UpdateState> => invoke<UpdateState>('update_download'),
  /** From `ready`: installs and restarts. Rejects with `job-running` while a job runs. */
  updateRestart: (): Promise<null> => invoke<null>('update_restart'),
}

export type Ipc = typeof ipc

/**
 * The events. Each returns a function that stops listening. After listening, read the state once with the
 * matching call (`appState`, `updateState`): an event that was sent before is not sent again.
 */
export const events = {
  onAppState: (handler: (state: AppState) => void): Promise<UnlistenFn> =>
    listen<AppState>('app-state', (event) => handler(event.payload)),
  onJobProgress: (handler: (progress: JobProgress) => void): Promise<UnlistenFn> =>
    listen<JobProgress>('job-progress', (event) => handler(event.payload)),
  onUpdateState: (handler: (state: UpdateState) => void): Promise<UnlistenFn> =>
    listen<UpdateState>('update-state', (event) => handler(event.payload)),
  onNavigate: (handler: (navigate: Navigate) => void): Promise<UnlistenFn> =>
    listen<Navigate>('navigate', (event) => handler(event.payload)),
}

export type Events = typeof events
