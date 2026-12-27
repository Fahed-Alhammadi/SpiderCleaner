/**
 * A stand-in for the Rust side, for the tests and for a plain browser run (`npm run dev` without Tauri).
 *
 * It answers with the shapes of `contract/*.json` and behaves like the flow: uninstall, verified removal,
 * leftovers, recovery folder, restore and delete. Everything lives in memory. It touches nothing.
 *
 * It is never part of the app: `main.tsx` loads it only where there is no Tauri, and a release build of the
 * web UI does not contain it. The real app asks in a native dialog that Rust opens. Here `consent` stands in
 * for that dialog, and its text is made from the backend's own copy of the plan, as Rust does.
 */
import appsCase from '../../contract/apps.json'
import iconsCase from '../../contract/icons.json'
import recoveryCase from '../../contract/recovery.json'
import sampleCase from '../../contract/sample.json'
import scanCase from '../../contract/scan.json'
import settingsCase from '../../contract/settings.json'
import sizesCase from '../../contract/sizes.json'
import stateCase from '../../contract/state.json'
import {
  MAX_PURGE_ITEMS,
  type AppLabel,
} from '../ipc'
import type {
  AboutInfo,
  InstalledWhen,
  AccessGap,
  ActionResult,
  ActionsResult,
  AppDataView,
  AppDetail,
  AppEntry,
  AppKey,
  AppSizeView,
  AppState,
  AppsView,
  CandidateView,
  ConfirmedState,
  DocumentId,
  EngineState,
  ErrorCode,
  Events,
  HistoryJob,
  Ipc,
  IpcError,
  ItemId,
  JobId,
  JobKind,
  JobOutcome,
  JobProgress,
  JobResult,
  Navigate,
  PlanActionView,
  PlanId,
  PlanView,
  Platform,
  RecoveryEntry,
  RemovedApp,
  RunningJob,
  RunOutcome,
  ScanId,
  ScanView,
  Settings,
  Stage,
  StartupView,
  UninstallChoice,
  UninstallPreview,
  UninstallResult,
  UpdateState,
} from '../ipc'
import { sampleApps, systemApps, type Behaviour, type SampleApp } from './sample'
// The picture the app serves for its own row (`src-tauri/src/icons.rs`), carried inside this stand-in as text.
// A build of the app does not contain it: it does not contain the stand-in.
import ownIconData from '../../src-tauri/icons/128x128.png?inline'

/**
 * `system-*`: a stand-in for a released build on a real system. The applications are still made up, but the
 * window is told what Rust tells it there: mode `system`, read-only reasons, previews, missing permissions.
 * `release` is a build that may not act on the computer at all. `disk-full` is a released build that could
 * not open its data at the start because the disk has no room: no engine, no sample data, no reset.
 */
export type Scenario =
  | 'sample'
  | 'release'
  | 'sample-damaged'
  | 'disk-full'
  | 'read-only'
  | 'journal-damaged'
  | 'system-macos'
  | 'system-linux'
  | 'system-windows'

const SYSTEM_OF: Partial<Record<Scenario, Platform>> = {
  'system-macos': 'macos',
  'system-linux': 'linux',
  'system-windows': 'windows',
}
const HOME_OF: Record<Platform, string> = { macos: '/Users/example', linux: '/home/example', windows: 'C:\\Users\\example' }

/** What the stand-in for the native dialog is asked. Made from the backend's own data. */
export interface MockPrompt {
  title: string
  body: string
  confirm: string
}

export interface MockOptions {
  scenario?: Scenario
  /** The applications to start with. Default: the sample system. */
  apps?: AppEntry[]
  /** Start with the recovery folder, the removals and the history of the contract cases. */
  seeded?: boolean
  /** How long one step of a job takes. Zero in tests. */
  stepMs?: number
  /** The stand-in for the native dialog. Default: yes. */
  consent?: (prompt: MockPrompt) => boolean | Promise<boolean>
  /** The Appearance setting to start with. */
  appearance?: Settings['appearance']
  /** False: About lists no link, as a build with the links switched off. Default: every link, as Rust lists them. */
  links?: boolean
  /** The identifier of an application whose uninstaller fails, whatever it does otherwise. */
  fails?: string
  now?: () => number
}

/**
 * What the Linux adapter answers when dpkg refused a removal and left the package installed with its note
 * (`ri`): its own first sentence, the note, then what dpkg printed, line by line. The words are the adapter's
 * (`crates/adapter-linux/src/adapter.rs`, `after_run`, `REMOVAL_NOTED`). A test holds the note to that file.
 */
export const DPKG_REMOVAL_NOTED =
  'The package is still installed. dpkg keeps a note that its removal was asked for (shown as "ri" or "pi" by dpkg -l). The note removes nothing by itself.'
export const dpkgRefusal = (pkg: string): string =>
  [
    `dpkg ended with an error. ${DPKG_REMOVAL_NOTED}`,
    `dpkg: error processing package ${pkg} (--remove):`,
    ` installed ${pkg} package pre-removal script subprocess returned error exit status 1`,
    'Errors were encountered while processing:',
    ` ${pkg}`,
  ].join('\n')

export interface MockBackend {
  ipc: Ipc
  events: Events
  /** The settings pages that were asked to open, in order. */
  openedSettings: AccessGap[]
  /** As if the menu item was chosen. */
  navigate: (to: Navigate['to']) => void
  /** As if something changed the content of an item while it lay in the recovery folder. */
  markChanged: (item: ItemId) => void
  /** As if a program ran from this leftover, or one of its files were open: a move skips it (`in-use`). */
  markInUse: (displayPath: string) => void
  /** As if the updater reached this state. */
  setUpdate: (update: UpdateState) => void
}

const copy = <T>(value: unknown): T => JSON.parse(JSON.stringify(value)) as T
const SAMPLE_ENGINE = copy<Extract<EngineState, { mode: 'sample' }>>(stateCase.sample.engine)
const SCAN_TEMPLATE = copy<ScanView>(scanCase.scan)
const TEMPLATE_ID = SCAN_TEMPLATE.app.key.id
const WINDOWS_TEMPLATE = copy<ScanView>(scanCase.scanWindows)
/**
 * What each sample application of a development run leaves behind, as the Rust side shows it: written from the
 * sample system itself, and a test of the Rust side holds the file to it (`src-tauri/src/sample.rs`). So the
 * pictures drawn from this stand-in show the rows the app shows. Each application is there as uninstalled alone
 * from a new sample system. An application the file does not know (one a test brings) gets the rows of
 * `contract/scan.json`, which hold one row of every kind.
 */
const SAMPLE_LEFTOVERS = sampleCase.macos as unknown as Record<
  string,
  { candidates: Omit<CandidateView, 'id'>[]; outside: ScanView['outside'] } | undefined
>

/**
 * The icons of the sample applications, as the Rust side serves them (`contract/icons.json`, which a test of
 * the Rust side writes): an SVG text, null for the one application without an icon, and `self` for
 * SpiderCleaner's own row, which gets the icon of the app.
 */
const SAMPLE_ICONS = iconsCase as Record<Platform, Record<string, string | null | undefined>>
/** The identifiers that are SpiderCleaner itself, whatever the system. Capitals do not count, as in Rust. */
const OWN_IDS = new Set(
  Object.values(SAMPLE_ICONS).flatMap((byId) => Object.keys(byId).filter((id) => byId[id] === 'self').map((id) => id.toLowerCase())),
)

/**
 * The size of each sample application of a development run and what it keeps, as the Rust side answers
 * `app_size` and `app_data` for it (`contract/sizes.json`, which a test of the Rust side writes from the
 * sample system). The stand-ins for a real system have their own (`sample.ts`).
 */
const SAMPLE_SIZES = (
  sizesCase as unknown as Record<Platform, Record<string, { size: AppSizeView; data: AppDataView; installed: InstalledWhen | null } | undefined>>
).macos
const SIZE_NOT_KNOWN: AppSizeView = { bytes: null, complete: true }
const noData = (state: AppDataView['state']): AppDataView => ({ state, places: [], totalBytes: 0, complete: true })

function ownIcon(): Blob {
  const binary = atob(ownIconData.slice(ownIconData.indexOf(',') + 1))
  return new Blob([Uint8Array.from(binary, (char) => char.charCodeAt(0))], { type: 'image/png' })
}

function refuse(code: ErrorCode, detail: string | null = null): never {
  const error: IpcError = { code, message: `sample backend: ${code}`, detail }
  throw error
}

const sameKey = (a: AppKey, b: AppKey) => a.source === b.source && a.scope === b.scope && a.id === b.id

/** An application as the list shows it: without what only the backend knows about it. */
function entryOf(app: SampleApp): AppEntry {
  const { key, name, version, publisher, blockers, installedFor, installed } = app
  return { key, name, version, publisher, blockers, installedFor, installed }
}

/** One identifier in place of the template's, also where the template writes it with a capital letter. */
function forApp(text: string, id: string): string {
  return text.replace(new RegExp(TEMPLATE_ID.replaceAll('.', '\\.'), 'gi'), (found) =>
    found === TEMPLATE_ID ? id : id.replace(/[^.]+$/, (last) => last.charAt(0).toUpperCase() + last.slice(1)),
  )
}

interface StoredPlan {
  view: PlanView
  changed: boolean
  subject: SampleApp | null
}

export function createMockBackend(options: MockOptions = {}): MockBackend {
  const scenario = options.scenario ?? 'sample'
  const stepMs = options.stepMs ?? 0
  const now = options.now ?? (() => Date.now())
  const consent = options.consent ?? (() => true)

  // ---- What the made-up system holds -------------------------------------------------------------------------
  let apps: SampleApp[] = []
  let removals: RemovedApp[] = []
  let recovery: RecoveryEntry[] = []
  let history: HistoryJob[] = []
  let orphans: string[] = []
  const changed = new Set<ItemId>()
  const inUse = new Set<string>()
  /** What was deleted for good: it is no leftover any more. */
  const deleted = new Set<string>()
  const pendingRestart = new Set<string>()
  const plans = new Map<PlanId, StoredPlan>()
  const scans = new Map<ScanId, ScanView>()
  let generation = 1
  let job: RunningJob | null = null
  // The slot is taken while a dialog is open. As in Rust, that is not a job and the state shows none.
  let confirming = false
  let cancel = false
  const system = SYSTEM_OF[scenario] ?? null
  let mode: 'sample' | 'system' | 'unavailable' =
    scenario === 'release' || scenario === 'sample-damaged' || scenario === 'disk-full' ? 'unavailable' : system ? 'system' : 'sample'
  let readOnly = scenario === 'read-only'
  let journalDamaged: number | null = scenario === 'journal-damaged' ? 12 : null
  let report: StartupView = copy(SAMPLE_ENGINE.report)
  let settings: Settings = { ...copy<Settings>(settingsCase.defaults), ...(options.appearance ? { appearance: options.appearance } : {}) }
  let update: UpdateState =
    scenario === 'release' || scenario === 'disk-full' || system
      ? { state: 'idle', lastCheckedAtMs: null }
      : { state: 'unsupported', reason: 'development-build' }
  const previews = new Map<PlanId, UninstallPreview>()
  /** The removals whose application left something in a place that cannot be read. */
  const unreadableOf = new Set<JobId>()
  /** Windows: where an application of the machine's list was installed, by the job that removed it. */
  const installedAt = new Map<JobId, string>()
  const openedSettings: AccessGap[] = []
  /** The icons that were read in this run. As in Rust, "no icon" is not kept: the next call asks again. */
  const icons = new Map<string, string>()

  let counter = 0x100
  const newId = () => (counter++).toString(16).padStart(32, '0')
  const digestOf = (id: string) => `${id.slice(-8)}${id}`.padEnd(64, 'a').slice(0, 64)

  function seed() {
    const given = options.apps
    apps = given
      ? given.map((app) => ({ behaviour: 'succeeds' as Behaviour, ...copy<AppEntry>(app) }))
      : system
        ? systemApps(system)
        : // The days are the ones the Rust side names for its sample system (`contract/sizes.json`).
          sampleApps().map((app) => ({ ...app, installed: SAMPLE_SIZES[app.key.id]?.installed ?? null }))
    if (options.fails) for (const app of apps) if (app.key.id === options.fails) app.behaviour = 'fails'
    removals = []
    recovery = []
    history = []
    orphans = []
    changed.clear()
    inUse.clear()
    deleted.clear()
    pendingRestart.clear()
    plans.clear()
    scans.clear()
    icons.clear()
    report = copy(SAMPLE_ENGINE.report)
    if (options.seeded || scenario === 'journal-damaged') {
      removals = copy<RemovedApp[]>(appsCase.removals.removed)
      recovery = copy<RecoveryEntry[]>(recoveryCase.journal.items)
      orphans = [...recoveryCase.journal.orphans]
      history = copy<HistoryJob[]>(recoveryCase.history.jobs).filter((entry) => entry.state === 'finished')
      apps = apps.filter((app) => !removals.some((removed) => sameKey(removed.app, app.key)))
      report.needsAttention = recovery.filter((item) => item.state === 'needs-attention').map((item) => item.item)
      report.orphans = [...orphans]
    }
  }
  seed()

  // ---- Events ------------------------------------------------------------------------------------------------
  const listeners = {
    appState: new Set<(state: AppState) => void>(),
    jobProgress: new Set<(progress: JobProgress) => void>(),
    updateState: new Set<(update: UpdateState) => void>(),
    navigate: new Set<(navigate: Navigate) => void>(),
  }
  const subscribe = <T>(set: Set<(value: T) => void>) => (handler: (value: T) => void) => {
    set.add(handler)
    return Promise.resolve(() => void set.delete(handler))
  }
  const events: Events = {
    onAppState: subscribe(listeners.appState),
    onJobProgress: subscribe(listeners.jobProgress),
    onUpdateState: subscribe(listeners.updateState),
    onNavigate: subscribe(listeners.navigate),
  }

  function engineState(): EngineState {
    if (mode === 'unavailable') {
      if (scenario === 'release') return { mode: 'unavailable', reason: 'no-adapter', canResetSample: false }
      // As Rust: only a damaged test folder can be reset. A full disk is cured by freeing space.
      if (scenario === 'disk-full') return { mode: 'unavailable', reason: 'disk-full', canResetSample: false }
      return { mode: 'unavailable', reason: 'sample-damaged', canResetSample: true }
    }
    if (system) {
      return {
        mode: 'system',
        platform: system,
        readOnly,
        journalDamaged,
        homePath: HOME_OF[system],
        report: copy(report),
        cleanupAvailable: true,
      }
    }
    return { ...SAMPLE_ENGINE, readOnly, journalDamaged, report: copy(report) }
  }
  const appState = (): AppState => ({ engine: engineState(), job: job ? { ...job } : null })
  const sendState = () => {
    const state = appState()
    for (const handler of listeners.appState) handler(state)
  }
  const setUpdate = (next: UpdateState) => {
    update = next
    for (const handler of listeners.updateState) handler(next)
  }
  const wait = (ms = stepMs) => (ms > 0 ? new Promise<void>((done) => setTimeout(done, ms)) : Promise.resolve())

  // ---- Icons -------------------------------------------------------------------------------------------------
  const iconKey = (key: AppKey) => `${key.source}|${key.scope}|${key.id}`
  /**
   * The SVG text of an application's icon, or null. Read from the made-up system only while the application
   * is installed there, then kept: an application that was uninstalled in this run still has its picture.
   */
  function iconText(key: AppKey): string | null {
    if (mode === 'unavailable') return null
    const kept = icons.get(iconKey(key))
    if (kept !== undefined) return kept
    if (!apps.some((app) => sameKey(app.key, key))) return null
    const text = SAMPLE_ICONS[system ?? 'macos'][key.id]
    if (typeof text !== 'string' || text === 'self') return null
    icons.set(iconKey(key), text)
    return text
  }

  // ---- Refusals ----------------------------------------------------------------------------------------------
  const needEngine = () => {
    if (mode === 'unavailable') refuse('unavailable')
  }
  const slotTaken = () => job !== null || confirming
  const needFreeSlot = () => {
    needEngine()
    if (slotTaken()) refuse('job-running')
  }
  /** A delete names every item in its dialog, so it takes only so many. */
  const needFewEnough = (count: number) => {
    if (count > MAX_PURGE_ITEMS) refuse('too-many-items', String(MAX_PURGE_ITEMS))
  }
  const needJournal = () => {
    if (journalDamaged !== null) refuse('journal-damaged', String(journalDamaged))
  }

  // ---- Plans -------------------------------------------------------------------------------------------------
  function keep(
    kind: PlanView['kind'],
    actions: PlanActionView[],
    subject: SampleApp | null,
    isChanged = false,
    preview: UninstallPreview | null = null,
  ): PlanView {
    const id = newId()
    const createdAtMs = now()
    const view: PlanView = {
      id,
      kind,
      digest: digestOf(id),
      createdAtMs,
      expiresAtMs: createdAtMs + 300_000,
      app: subject ? { key: subject.key, name: subject.name, version: subject.version } : null,
      actions,
      bytes: actions.reduce((sum, action) => sum + ('bytes' in action ? action.bytes : 0), 0),
      preview,
    }
    plans.set(id, { view, changed: isChanged, subject })
    if (preview) previews.set(id, preview)
    // At most eight plans wait. The oldest is dropped.
    while (plans.size > 8) {
      const oldest = plans.keys().next().value!
      plans.delete(oldest)
      previews.delete(oldest)
    }
    return copy(view)
  }

  function itemsFor(ids: ItemId[]): RecoveryEntry[] {
    if (ids.length === 0) refuse('nothing-selected')
    return ids.map((id) => recovery.find((item) => item.item === id) ?? refuse('unknown-item'))
  }

  function promptFor(plan: StoredPlan): MockPrompt {
    const { view } = plan
    const name = view.app?.name ?? 'the application'
    const paths = view.actions.flatMap((action) => ('displayPath' in action ? [action.displayPath] : []))
    const count = view.actions.length
    // The stand-in for a real system says so too: its applications are as made up as the others.
    const lead = system
      ? 'A stand-in for a real system. These applications are made up. Nothing on this computer is changed.'
      : 'Sample data. Nothing on this computer is changed.'
    const tail = `Plan ${view.digest.slice(0, 8)}`
    const text = (title: string, lines: string[], confirm: string): MockPrompt => ({
      title,
      body: [lead, ...lines, tail].join('\n\n'),
      confirm,
    })
    const preview = previews.get(view.id)
    switch (view.kind) {
      case 'uninstall':
        if (preview) {
          // From the backend's own copy of the preview, as Rust writes it from its own.
          const how: Record<UninstallPreview['method'], string> = {
            'mac-trash':
              'SpiderCleaner moves the application to the Trash. You can put it back from there until you empty the Trash.',
            'apt-remove': `SpiderCleaner asks the package system to remove this package:\n${preview.removes.join('\n')}`,
            'flatpak-user': `SpiderCleaner asks Flatpak to remove this application for your user:\n${preview.removes.join('\n')}`,
            'windows-uninstaller': 'The uninstaller of the application opens. Follow its windows. SpiderCleaner waits for it.',
            'windows-msi': 'Windows Installer removes the application. Follow its windows. SpiderCleaner waits for it.',
          }
          return text(
            `Uninstall ${name}?`,
            [
              `${name}, ${view.app?.version ?? 'version not known'}, ${view.app?.key.id ?? ''}`,
              how[preview.method],
              ...(preview.command ? [`This is started:\n${preview.command}`] : []),
              ...(preview.method === 'apt-remove' && preview.options.removeSystemSettings
                ? ['Settings of the package for the whole system are removed too. Settings in your home folder are not touched.']
                : []),
              ...(preview.elevation === 'system-prompt'
                ? ['The system asks for your password once. SpiderCleaner never sees it.']
                : preview.elevation === 'uninstaller-may-ask'
                  ? ['The uninstaller may ask for administrator rights by itself.']
                  : []),
              'Then SpiderCleaner checks that the application is gone. Leftovers are not touched in this step.',
            ],
            'Uninstall',
          )
        }
        return text(
          `Uninstall ${name}?`,
          [
            `${name}, ${view.app?.version ?? 'version not known'}, ${view.app?.key.id ?? ''}`,
            'SpiderCleaner starts the system\u2019s own uninstaller. An uninstall cannot be undone from here. Then it checks that the application is gone. Leftovers are not touched in this step.',
          ],
          'Uninstall',
        )
      case 'cleanup':
        return text(
          `Move ${count} leftovers of ${name} to the recovery folder?`,
          [paths.join('\n'), 'Nothing is deleted. You can put each one back from Recovery.'],
          'Move to recovery folder',
        )
      case 'restore':
        return text(
          `Put ${count} items back?`,
          [
            paths.join('\n'),
            'Each one goes back to where it was. Nothing is replaced: an item whose place is taken stays in the recovery folder.',
          ],
          'Restore',
        )
      case 'purge':
        return plan.changed
          ? text(
              `Delete ${count} changed items for good?`,
              [
                paths.join('\n'),
                'The content is not what SpiderCleaner moved in. It is deleted as it is now. This cannot be undone.',
              ],
              'Delete changed content',
            )
          : text(`Delete ${count} items for good?`, [paths.join('\n'), 'This cannot be undone.'], 'Delete for good')
    }
  }

  // ---- Jobs --------------------------------------------------------------------------------------------------
  async function stage(id: JobId, kind: JobKind, name: Stage, done: number, total: number) {
    if (!job) return
    job = { ...job, job: id, stage: name, done, total }
    const progress: JobProgress = { job: id, kind, stage: name, done, total }
    for (const handler of listeners.jobProgress) handler(progress)
    await wait()
  }

  function record(
    id: JobId,
    kind: JobKind,
    plan: StoredPlan,
    outcome: JobOutcome,
    startedAtMs: number,
    actions: HistoryJob['actions'],
    app: AppLabel | null = plan.view.app,
  ) {
    history.unshift({
      id,
      kind,
      plan: plan.view.id,
      state: 'finished',
      outcome,
      startedAtMs,
      finishedAtMs: now(),
      app,
      actions,
    })
  }

  async function runUninstall(plan: StoredPlan, id: JobId, startedAtMs: number): Promise<JobResult> {
    const subject = plan.subject!
    const label = plan.view.app!
    const base = { kind: 'uninstall' as const, job: id, plan: plan.view.id, app: label }
    const end = (result: Omit<UninstallResult, 'job' | 'plan' | 'app'>, stored: string | null): JobResult => {
      record(id, 'uninstall', plan, result.outcome, startedAtMs, [
        {
          index: 0,
          action: 'native-uninstall',
          result: result.verifiedRemoved ? 'done' : 'failed',
          reason: stored,
          item: null,
          displayPath: null,
        },
      ])
      return { ...base, ...result }
    }
    const notRemoved = (
      outcome: JobOutcome,
      native: UninstallResult['native'],
      code: 'native-failed' | 'cancelled' | 'needs-restart' | 'still-installed',
    ) => end({ outcome, native, verifiedRemoved: false, verifiedAtMs: null, reason: { kind: 'not-removed', code } }, code)

    // As Rust: the icon is read once before the uninstall, so the pages that follow can still show it.
    iconText(subject.key)
    await stage(id, 'uninstall', 'preflight', 0, 1)
    if (cancel) return notRemoved('cancelled', null, 'cancelled')
    await stage(id, 'uninstall', 'native-uninstall', 0, 1)
    await wait(stepMs * 2)
    // What a real system can answer instead of an outcome. The job is closed as failed and the call rejects.
    if (subject.behaviour === 'permission-needed' || subject.behaviour === 'preview-changed') {
      end({ outcome: 'failed', native: null, verifiedRemoved: false, verifiedAtMs: null, reason: null }, null)
      const gap: AccessGap = 'mac-app-management'
      return refuse(subject.behaviour, subject.behaviour === 'permission-needed' ? gap : null)
    }
    switch (subject.behaviour) {
      case 'fails':
        // A package of a Linux system: the adapter's own text for a removal that dpkg refused, with its lines.
        return notRemoved(
          'failed',
          { outcome: 'failed', exitCode: 1, message: subject.method === 'apt-remove' ? dpkgRefusal(subject.key.id) : 'exit code 1' },
          'native-failed',
        )
      case 'cancelled':
        return notRemoved('cancelled', { outcome: 'cancelled' }, 'cancelled')
      default:
    }
    await stage(id, 'uninstall', 'verify', 0, 1)
    if (subject.behaviour === 'needs-restart') {
      pendingRestart.add(subject.key.id)
      return notRemoved('failed', { outcome: 'needs-restart' }, 'needs-restart')
    }
    if (subject.behaviour === 'says-done-but-stays') {
      return notRemoved('failed', { outcome: 'succeeded' }, 'still-installed')
    }
    apps = apps.filter((app) => !sameKey(app.key, subject.key))
    generation += 1
    const verifiedAtMs = now()
    removals.unshift({ job: id, app: subject.key, name: subject.name, version: subject.version, verifiedAtMs, canScan: true })
    if (subject.unreadable) unreadableOf.add(id)
    if (subject.location) installedAt.set(id, subject.location)
    return end({ outcome: 'completed', native: { outcome: 'succeeded' }, verifiedRemoved: true, verifiedAtMs, reason: null }, null)
  }

  async function runActions(plan: StoredPlan, id: JobId, startedAtMs: number): Promise<JobResult> {
    const kind = plan.view.kind as 'cleanup' | 'restore' | 'purge'
    const stageName: Stage = kind === 'cleanup' ? 'quarantine' : kind
    const total = plan.view.actions.length
    const results: ActionResult[] = []
    let bytes = 0
    let cancelled = false
    // A restore or a purge names no application. The history names the one all its items belong to.
    const owners = new Map<string, AppLabel>()
    for (const action of plan.view.actions) {
      const owned = 'item' in action ? recovery.find((item) => item.item === action.item) : undefined
      if (owned) owners.set(`${owned.app.source}/${owned.app.scope}/${owned.app.id}`, { key: owned.app, name: owned.appName, version: null })
    }
    await stage(id, kind, 'preflight', 0, total)
    for (const [index, action] of plan.view.actions.entries()) {
      if (action.type === 'native-uninstall') continue
      const line = (result: ActionResult['result'], reason: ActionResult['reason'] = null) =>
        results.push({
          index,
          action: action.type,
          item: action.item,
          path: action.type === 'quarantine' ? action.path : action.type === 'restore' ? action.to : action.original,
          displayPath: action.displayPath,
          result,
          reason,
        })
      if (cancel) {
        cancelled = true
        line('cancelled', { kind: 'skip', code: 'cancelled' })
        continue
      }
      await stage(id, kind, stageName, index, total)
      const entry = recovery.find((item) => item.item === action.item)
      if (action.type === 'quarantine' && inUse.has(action.displayPath)) {
        // As Rust does: every file is asked first, and a folder a program runs from stays where it is.
        line('skipped', { kind: 'skip', code: 'in-use' })
        continue
      }
      if (action.type === 'quarantine') {
        recovery.unshift({
          item: action.item,
          state: 'committed',
          app: plan.subject!.key,
          appName: plan.subject!.name,
          category: action.category,
          original: action.path,
          displayPath: action.displayPath,
          kind: action.kind,
          bytes: action.bytes,
          entries: action.entries,
          quarantinedAtMs: now(),
          plan: plan.view.id,
        })
        line('done')
      } else if (!entry) {
        line('skipped', { kind: 'skip', code: 'missing' })
        continue
      } else if (action.type === 'restore') {
        if (entry.state === 'needs-attention') {
          line('skipped', { kind: 'skip', code: 'stale' })
          continue
        }
        recovery = recovery.filter((item) => item !== entry)
        line('done', changed.has(entry.item) ? { kind: 'changed-in-recovery' } : null)
      } else {
        // A purge deletes only what is exactly as it was moved in, unless the plan says "changed content".
        if (!plan.changed && (changed.has(entry.item) || entry.state === 'needs-attention')) {
          line('skipped', { kind: 'skip', code: 'stale' })
          continue
        }
        recovery = recovery.filter((item) => item !== entry)
        deleted.add(entry.displayPath)
        line('done')
      }
      changed.delete(action.item)
      bytes += action.bytes
    }
    const done = results.filter((result) => result.result === 'done').length
    // As the engine decides it: nothing done and every action skipped is "skipped", not "failed".
    const outcome: JobOutcome =
      done === total
        ? 'completed'
        : cancelled
          ? 'cancelled'
          : done > 0
            ? 'partial'
            : results.every((result) => result.result === 'skipped')
              ? 'skipped'
              : 'failed'
    const needsAttention = recovery.filter((item) => item.state === 'needs-attention').map((item) => item.item)
    report = { ...report, needsAttention }
    record(
      id,
      kind,
      plan,
      outcome,
      startedAtMs,
      results.map((result) => ({
        index: result.index,
        action: result.action,
        result: result.result,
        reason: result.reason?.kind === 'skip' ? result.reason.code : (result.reason?.kind ?? null),
        item: result.item,
        displayPath: result.displayPath,
      })),
      plan.view.app ?? (owners.size === 1 ? [...owners.values()][0]! : null),
    )
    const result: ActionsResult = { job: id, plan: plan.view.id, outcome, actions: results, done, bytes, needsAttention }
    return { kind, ...result }
  }

  async function runPlan(planId: PlanId): Promise<RunOutcome> {
    needEngine()
    const plan = plans.get(planId) ?? refuse('unknown-plan')
    if (slotTaken()) refuse('job-running')
    const kind = plan.view.kind
    // The slot is taken as "confirming": the dialog is open, no job has started, and the state shows none.
    confirming = true
    cancel = false
    let started = false
    try {
      plans.delete(planId)
      needJournal()
      if (now() > plan.view.expiresAtMs) refuse('plan-expired')
      if (kind === 'purge') needFewEnough(plan.view.actions.length)
      const yes = await consent(promptFor(plan))
      if (!yes) return { status: 'declined', plan: planId }
      // After the yes the job is there, without a stage until the engine reports one.
      const startedAtMs = now()
      job = { plan: planId, kind, job: null, stage: null, done: 0, total: plan.view.actions.length, cancelRequested: false, startedAtMs }
      started = true
      sendState()
      if (readOnly) {
        // A start that met a held lock did not use the plan up.
        plans.set(planId, plan)
        refuse('busy')
      }
      const id = newId()
      const result = kind === 'uninstall' ? await runUninstall(plan, id, startedAtMs) : await runActions(plan, id, startedAtMs)
      return { status: 'finished', result: copy(result) }
    } finally {
      // A plan that was kept for another try (a held lock) keeps its preview.
      if (!plans.has(planId)) previews.delete(planId)
      confirming = false
      job = null
      cancel = false
      // As in Rust: the window hears of a job's start and end, not of a dialog that was answered with no.
      if (started) sendState()
    }
  }

  /** A step with its own dialog that is no job: the slot is taken, the state shows no job. */
  async function confirmed(prompt: MockPrompt, work: () => void): Promise<ConfirmedState> {
    confirming = true
    try {
      if (!(await consent(prompt))) return { status: 'declined' }
      work()
    } finally {
      confirming = false
    }
    sendState()
    return { status: 'done', state: appState() }
  }

  // ---- The calls ---------------------------------------------------------------------------------------------
  const call = <A extends unknown[], R>(work: (...args: A) => R | Promise<R>) => {
    return async (...args: A): Promise<R> => {
      await wait(Math.min(stepMs, 120))
      return work(...args)
    }
  }

  const about = (): AboutInfo => ({
    ...copy<AboutInfo>(options.links === false ? settingsCase.about : settingsCase.aboutWithLinks),
    year: new Date(now()).getFullYear(),
  })

  const ipc: Ipc = {
    appState: call(appState),
    refreshState: call(() => {
      if (mode === 'unavailable') return appState()
      if (slotTaken()) refuse('job-running')
      const state = appState()
      for (const handler of listeners.appState) handler(state)
      return state
    }),

    listApps: call((): AppsView => {
      needEngine()
      return {
        generation,
        takenAtMs: now(),
        complete: true,
        sample: mode === 'sample',
        apps: apps.map((app) => copy<AppEntry>(entryOf(app))),
      }
    }),
    appDetail: call((key: AppKey): AppDetail => {
      needEngine()
      const subject = apps.find((app) => sameKey(app.key, key)) ?? refuse('unknown-app')
      // The made-up system of a development build has nothing to add to its list.
      if (!system) return { key: copy(subject.key), readOnly: [], method: null, location: null }
      return {
        key: copy(subject.key),
        readOnly: copy(subject.readOnly ?? []),
        method: subject.method ?? null,
        location: subject.location ?? null,
      }
    }),
    // Never a refusal: without an engine, for an application nobody knows and for one without an icon the
    // answer is "no icon". SpiderCleaner's own row gets the icon of the app, in every mode.
    appIcon: call((key: AppKey): Blob | null => {
      if (OWN_IDS.has(key.id.toLowerCase())) return ownIcon()
      const text = iconText(key)
      return text === null ? null : new Blob([text], { type: 'image/svg+xml' })
    }),
    // Never a refusal, as in Rust: without an engine and for an application that is not listed (any more) the
    // size is not known. A size of zero is never made up.
    appSize: call((key: AppKey): AppSizeView => {
      const subject = mode === 'unavailable' ? undefined : apps.find((app) => sameKey(app.key, key))
      if (!subject) return { ...SIZE_NOT_KNOWN }
      return copy<AppSizeView>((system ? subject.size : SAMPLE_SIZES[key.id]?.size) ?? SIZE_NOT_KNOWN)
    }),
    // Never a refusal either. In the order Rust asks: no engine, then a job or an open dialog ("busy": the job
    // may be moving the very folders), then whether the application is still listed.
    appData: call((key: AppKey): AppDataView => {
      if (mode === 'unavailable') return noData('gone')
      if (slotTaken()) return noData('busy')
      const subject = apps.find((app) => sameKey(app.key, key))
      if (!subject) return noData('gone')
      if (!system) return copy<AppDataView>(SAMPLE_SIZES[key.id]?.data ?? noData('unsupported'))
      if (!subject.keeps) return noData('unsupported')
      const places = copy<AppDataView['places']>(subject.keeps)
      return {
        state: 'measured',
        places,
        totalBytes: places.reduce((sum, place) => sum + (place.bytes ?? 0), 0),
        // A place that was not measured makes the sum a lower bound.
        complete: places.every((place) => place.bytes !== null),
      }
    }),
    listRemovals: call(() => {
      needEngine()
      return { removed: copy<RemovedApp[]>(removals) }
    }),
    listRecovery: call(() => {
      needEngine()
      if (journalDamaged !== null) {
        return {
          source: 'manifests' as const,
          items: copy<RecoveryEntry[]>(recovery.filter((item) => item.state === 'committed')),
          unreadable: [...recoveryCase.manifests.unreadable],
          orphans: [],
        }
      }
      return { source: 'journal' as const, items: copy<RecoveryEntry[]>(recovery), unreadable: [], orphans: [...orphans] }
    }),
    listHistory: call((limit: number) => {
      needEngine()
      if (!Number.isInteger(limit) || limit < 1 || limit > 500) refuse('bad-argument')
      return { jobs: copy<HistoryJob[]>(history.slice(0, limit)) }
    }),

    planUninstall: call((key: AppKey, options: UninstallChoice = { removeSystemSettings: false }) => {
      needFreeSlot()
      needJournal()
      const subject = apps.find((app) => sameKey(app.key, key)) ?? refuse('unknown-app')
      if (subject.blockers.length > 0) refuse('blocked', subject.blockers[0])
      // On a real system the adapter works out first what the uninstall will do.
      const preview: UninstallPreview | null =
        system && subject.method
          ? {
              app: copy(subject.key),
              method: subject.method,
              // Only apt has system settings to remove.
              options: { removeSystemSettings: subject.method === 'apt-remove' && options.removeSystemSettings },
              removes: [subject.method === 'mac-trash' ? `${subject.name}.app` : (subject.location ?? subject.name)],
              // As the Windows adapter says it: an entry of the machine's list may ask, unless Windows Installer has
              // the product for this user alone.
              elevation:
                subject.method === 'apt-remove'
                  ? 'system-prompt'
                  : subject.key.scope === 'machine' &&
                      subject.method.startsWith('windows') &&
                      !(subject.method === 'windows-msi' && subject.installedFor === 'this-user')
                    ? 'uninstaller-may-ask'
                    : 'none',
              installedFor: subject.installedFor,
              // Windows: the program the entry names, as the dialog shows it.
              command:
                subject.method === 'windows-uninstaller'
                  ? `"${subject.location ?? subject.name}\\uninstall.exe"`
                  : subject.method === 'windows-msi'
                    ? `msiexec.exe /x ${subject.key.id}`
                    : null,
            }
          : null
      return keep(
        'uninstall',
        [{ type: 'native-uninstall', app: subject.key, name: subject.name, version: subject.version }],
        subject,
        false,
        preview,
      )
    }),
    scanLeftovers: call((removal: JobId): ScanView => {
      needFreeSlot()
      const removed = removals.find((entry) => entry.job === removal)
      if (!removed || !removed.canScan) refuse('removal-not-on-hand')
      if (apps.some((app) => sameKey(app.key, removed.app))) refuse('not-removed', 'still-installed')
      const id = newId()
      const inRecovery = new Set(recovery.map((item) => item.displayPath))
      // Which places a real system has: all of the template on macOS, one on Linux. Windows has its own rows.
      const places = (candidate: CandidateView): CandidateView | null => {
        if (!system || system === 'macos') return candidate
        if (system === 'windows' || removed.app.source !== 'flatpak' || candidate.class !== 'verified-app-data') return null
        const path = ['.var', 'app', removed.app.id]
        return { ...candidate, place: 'flatpak-app-data', path, displayPath: `~/${path.join('/')}`, category: 'data', kind: 'directory' }
      }
      const closed = Boolean(system === 'macos' && unreadableOf.has(removed.job))
      // The sample system of a development run: the rows the Rust side shows for this application.
      const sample = system ? undefined : SAMPLE_LEFTOVERS[removed.app.id]
      const rows: CandidateView[] = sample
        ? sample.candidates.map((candidate) => ({ ...copy<Omit<CandidateView, 'id'>>(candidate), id: newId() }))
        : SCAN_TEMPLATE.candidates.map((candidate) => ({
            ...copy<CandidateView>(candidate),
            id: newId(),
            path: candidate.path.map((part) => forApp(part, removed.app.id)),
            displayPath: forApp(candidate.displayPath, removed.app.id),
          }))
      const candidates: CandidateView[] = rows
        .flatMap((candidate) => {
          const placed = places(candidate)
          return placed ? [placed] : []
        })
        // One per place: Linux has a single one.
        .filter((candidate, index, all) => all.findIndex((other) => other.displayPath === candidate.displayPath) === index)
        .filter((candidate) => !inRecovery.has(candidate.displayPath) && !deleted.has(candidate.displayPath))
        // What lies in a place that cannot be read is not known, so it is not listed.
        .filter((candidate) => !(closed && candidate.place === 'mac-containers'))
      // Windows: an entry of the user leaves its install folder below AppData\Local\Programs (it can be chosen) and
      // a folder named like it (it cannot). An entry of the machine leaves a folder in Program Files: only named.
      const outside: ScanView['outside'] = sample ? copy(sample.outside) : []
      if (system === 'windows') {
        const named = (text: string) => text.replaceAll(WINDOWS_TEMPLATE.app.name ?? '', removed.name)
        if (removed.app.scope === 'current-user') {
          for (const candidate of WINDOWS_TEMPLATE.candidates) {
            const displayPath = named(candidate.displayPath)
            if (inRecovery.has(displayPath)) continue
            candidates.push({ ...copy<CandidateView>(candidate), id: newId(), path: candidate.path.map(named), displayPath })
          }
        } else {
          // In Program Files: it needs administrator rights. Anywhere else (a product of one user in a folder of
          // its own choice): another place. Either way it is only named.
          const where = installedAt.get(removed.job) ?? `C:\\Program Files\\${removed.name}`
          outside.push({ displayPath: where, reason: where.startsWith('C:\\Program Files') ? 'needs-administrator' : 'other-location' })
        }
      }
      const scan: ScanView = {
        id,
        removal,
        app: { key: removed.app, name: removed.name, version: removed.version },
        takenAtMs: now(),
        candidates,
        unreadable: closed ? [{ place: 'mac-containers', displayPath: '~/Library/Containers' }] : [],
        accessGap: closed ? 'mac-full-disk-access' : null,
        outside,
        cleanupAvailable: true,
      }
      scans.set(id, scan)
      return copy(scan)
    }),
    planCleanup: call((scanId: ScanId, ids: string[]) => {
      needFreeSlot()
      needJournal()
      if (ids.length === 0) refuse('nothing-selected')
      const scan = scans.get(scanId) ?? refuse('unknown-scan')
      const actions = ids.map((id): PlanActionView => {
        const candidate = scan.candidates.find((entry) => entry.id === id) ?? refuse('unknown-candidate')
        if (!candidate.selectable) refuse('not-selectable')
        return {
          type: 'quarantine',
          item: newId(),
          path: candidate.path,
          displayPath: candidate.displayPath,
          kind: candidate.kind,
          category: candidate.category,
          class: candidate.class,
          bytes: candidate.bytes ?? 0,
          entries: candidate.entries ?? 0,
        }
      })
      const subject: SampleApp = {
        key: scan.app.key,
        name: scan.app.name ?? scan.app.key.id,
        version: scan.app.version,
        publisher: null,
        blockers: [],
        installedFor: null,
        installed: null,
        behaviour: 'succeeds',
      }
      return keep('cleanup', actions, subject)
    }),
    planRestore: call((ids: ItemId[]) => {
      needFreeSlot()
      needJournal()
      return keep(
        'restore',
        itemsFor(ids).map((item) => ({
          type: 'restore',
          item: item.item,
          to: item.original,
          displayPath: item.displayPath,
          kind: item.kind,
          bytes: item.bytes,
          entries: item.entries,
        })),
        null,
      )
    }),
    planPurge: call((ids: ItemId[]) => {
      if (ids.length === 0) refuse('nothing-selected')
      needFewEnough(ids.length)
      needFreeSlot()
      needJournal()
      const items = itemsFor(ids)
      for (const item of items) if (item.state !== 'committed') refuse('item-not-ready', item.state)
      return keep(
        'purge',
        items.map((item) => ({
          type: 'purge',
          item: item.item,
          original: item.original,
          displayPath: item.displayPath,
          kind: item.kind,
          bytes: item.bytes,
          entries: item.entries,
          content: { is: 'as-recorded' },
        })),
        null,
      )
    }),
    planPurgeChanged: call((ids: ItemId[]) => {
      if (ids.length === 0) refuse('nothing-selected')
      needFewEnough(ids.length)
      needFreeSlot()
      needJournal()
      const items = itemsFor(ids)
      for (const item of items) if (!changed.has(item.item) && item.state !== 'needs-attention') refuse('not-changed')
      return keep(
        'purge',
        items.map((item) => ({
          type: 'purge',
          item: item.item,
          original: item.original,
          displayPath: item.displayPath,
          kind: item.kind,
          bytes: item.bytes,
          entries: item.entries,
          content: {
            is: 'changed',
            found: item.kind === 'file' ? null : { kind: item.kind, bytes: item.bytes + 512, entries: item.entries + 1 },
          },
        })),
        null,
        true,
      )
    }),
    discardPlan: call((plan: PlanId) => {
      plans.delete(plan)
      previews.delete(plan)
      return null
    }),
    runPlan,
    cancelJob: call(() => {
      if (!job) return false
      cancel = true
      job = { ...job, cancelRequested: true }
      sendState()
      return true
    }),
    rebuildJournal: async () => {
      needFreeSlot()
      if (readOnly) refuse('busy')
      // A journal that is whole needs no new one: nothing is asked.
      if (journalDamaged === null) return { status: 'done', state: appState() }
      const line = journalDamaged
      return confirmed(
        {
          title: 'Start a new recovery journal?',
          body: `Sample data. Nothing on this computer is changed.\n\nThe journal of the recovery folder is damaged at line ${line}. SpiderCleaner keeps the damaged file under a new name and starts a new journal.`,
          confirm: 'Start a new journal',
        },
        () => {
          journalDamaged = null
          const after = copy<StartupView>(stateCase.afterRebuild.engine.report)
          report = {
            ...after,
            adopted: recovery.filter((item) => item.state === 'committed').map((item) => item.item),
            needsAttention: recovery.filter((item) => item.state === 'needs-attention').map((item) => item.item),
          }
          orphans = [...after.orphans]
        },
      )
    },
    resetSampleData: async () => {
      if (scenario === 'release' || scenario === 'disk-full' || system) refuse('sample-only')
      if (slotTaken()) refuse('job-running')
      if (readOnly) refuse('busy')
      return confirmed(
        {
          title: 'Reset the sample data?',
          body: 'The made-up applications, the recovery folder and the history of this development build are replaced by a fresh set. Nothing else on this computer is changed.',
          confirm: 'Reset sample data',
        },
        () => {
          mode = 'sample'
          journalDamaged = null
          generation += 1
          seed()
        },
      )
    },
    samplePlayRestart: call(() => {
      // As Rust: a build without sample data says so. A damaged test folder is sample data without an engine.
      if (scenario === 'release' || scenario === 'disk-full' || system) refuse('sample-only')
      if (mode !== 'sample') refuse('unavailable')
      if (slotTaken()) refuse('job-running')
      if (readOnly) refuse('busy')
      const count = pendingRestart.size
      apps = apps.filter((app) => !pendingRestart.has(app.key.id))
      pendingRestart.clear()
      if (count > 0) generation += 1
      return count
    }),

    getSettings: call(() => ({ ...settings })),
    setSettings: call((change) => {
      settings = { ...settings, ...change }
      return { ...settings }
    }),
    aboutInfo: call(about),
    aboutDocument: call((document: DocumentId) => {
      if (!about().documents.includes(document)) refuse('document-unavailable')
      const text =
        document === 'license'
          ? settingsCase.document.text
          : 'Sample text. The app shows the bundled text of the installed version here.\n'
      return { document, text }
    }),
    openSettings: call((gap: AccessGap) => {
      // Only macOS has such pages. The address is the backend's own, as it is Rust's in the app.
      if (system !== 'macos') refuse('link-unavailable')
      openedSettings.push(gap)
      return null
    }),
    openLink: call((link) => {
      if (!about().links.includes(link)) refuse('link-unavailable')
      return null
    }),

    updateState: call(() => update),
    // As in Rust: the call answers at once with `checking`. The check goes on by itself and its end comes
    // with the `update-state` event.
    updateCheck: async () => {
      if (update.state === 'unsupported') refuse('update-unavailable')
      if (update.state === 'checking' || update.state === 'downloading' || update.state === 'ready') return update
      setUpdate({ state: 'checking', manual: true })
      void wait(stepMs * 3).then(() => {
        if (settings.automaticUpdates) void download()
        else setUpdate({ state: 'available', version: '0.2.0' })
      })
      return update
    },
    updateDownload: async () => {
      if (update.state === 'unsupported') refuse('update-unavailable')
      if (update.state !== 'available') refuse('update-not-ready')
      void download()
      return update
    },
    updateRestart: call(() => {
      if (update.state === 'unsupported') refuse('update-unavailable')
      if (update.state !== 'ready') refuse('update-not-ready')
      if (slotTaken()) refuse('job-running')
      // A browser tab cannot restart an app. The stand-in goes back to the start.
      setUpdate({ state: 'idle', lastCheckedAtMs: now() })
      return null
    }),
  }

  async function download() {
    const totalBytes = 8_388_608
    setUpdate({ state: 'downloading', version: '0.2.0', downloadedBytes: 0, totalBytes })
    for (let part = 1; part <= 4; part += 1) {
      await wait(stepMs * 2)
      setUpdate({ state: 'downloading', version: '0.2.0', downloadedBytes: (totalBytes / 4) * part, totalBytes })
    }
    setUpdate({ state: 'ready', version: '0.2.0' })
  }

  return {
    ipc,
    events,
    navigate: (to) => {
      for (const handler of listeners.navigate) handler({ to })
    },
    markChanged: (item) => void changed.add(item),
    markInUse: (displayPath) => void inUse.add(displayPath),
    setUpdate,
    openedSettings,
  }
}
