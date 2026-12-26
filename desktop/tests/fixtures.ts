/**
 * The cases of `contract/*.json` with their types, for the tests of the web UI.
 *
 * The Rust tests (`src-tauri/src/dto/tests.rs`) build every one of these values and compare the JSON, so a
 * screen that is tested with them is tested with what Rust really sends. Use these as the answers of a fake
 * `ipc`. Do not write such objects by hand in a test: a hand-written one proves nothing about the Rust side.
 *
 * A JSON import has wide types (`string`, not `'macos'`), so each case is given its type here by a cast.
 * `contract.test.ts` checks every value that comes from a list against that list.
 */
import type {
  AboutDocument,
  AboutInfo,
  AppDataView,
  AppDetail,
  AppSizeView,
  AppState,
  AppsView,
  ConfirmedState,
  HistoryView,
  IpcError,
  JobProgress,
  Navigate,
  PlanView,
  RecoveryView,
  RemovalsView,
  RunOutcome,
  ScanView,
  Settings,
  SettingsChange,
  UpdateState,
} from '../src/ipc'
import apps from '../contract/apps.json'
import errors from '../contract/errors.json'
import plans from '../contract/plans.json'
import recovery from '../contract/recovery.json'
import results from '../contract/results.json'
import scan from '../contract/scan.json'
import settings from '../contract/settings.json'
import state from '../contract/state.json'
import updates from '../contract/updates.json'

function typed<T>(value: unknown): T {
  return value as T
}

export const fixtures = {
  state: {
    sample: typed<AppState>(state.sample),
    running: typed<AppState>(state.running),
    starting: typed<AppState>(state.starting),
    readOnly: typed<AppState>(state.readOnly),
    journalDamaged: typed<AppState>(state.journalDamaged),
    afterRebuild: typed<AppState>(state.afterRebuild),
    system: typed<AppState>(state.system),
    systemWindows: typed<AppState>(state.systemWindows),
    unavailableRelease: typed<AppState>(state.unavailableRelease),
    unavailableDamaged: typed<AppState>(state.unavailableDamaged),
    unavailableDiskFull: typed<AppState>(state.unavailableDiskFull),
    jobProgress: typed<JobProgress>(state.jobProgress),
    navigate: typed<Navigate>(state.navigate),
    confirmedDeclined: typed<ConfirmedState>(state.confirmedDeclined),
    confirmedDone: typed<ConfirmedState>(state.confirmedDone),
  },
  apps: typed<AppsView>(apps.apps),
  appsWindowsMsi: typed<AppsView>(apps.appsWindowsMsi),
  removals: typed<RemovalsView>(apps.removals),
  detail: {
    offered: typed<AppDetail>(apps.detailOffered),
    readOnly: typed<AppDetail>(apps.detailReadOnly),
    notThisUser: typed<AppDetail>(apps.detailNotThisUser),
    sample: typed<AppDetail>(apps.detailSample),
  },
  size: {
    measured: typed<AppSizeView>(apps.sizeMeasured),
    incomplete: typed<AppSizeView>(apps.sizeIncomplete),
    notKnown: typed<AppSizeView>(apps.sizeNotKnown),
  },
  data: {
    measured: typed<AppDataView>(apps.dataMeasured),
    nothingKept: typed<AppDataView>(apps.dataNothingKept),
    unsupported: typed<AppDataView>(apps.dataUnsupported),
    busy: typed<AppDataView>(apps.dataBusy),
    gone: typed<AppDataView>(apps.dataGone),
  },
  scan: typed<ScanView>(scan.scan),
  scanUnreadable: typed<ScanView>(scan.scanUnreadable),
  scanWindows: typed<ScanView>(scan.scanWindows),
  plans: {
    uninstall: typed<PlanView>(plans.uninstall),
    uninstallApt: typed<PlanView>(plans.uninstallApt),
    uninstallMsiOwn: typed<PlanView>(plans.uninstallMsiOwn),
    cleanup: typed<PlanView>(plans.cleanup),
    restore: typed<PlanView>(plans.restore),
    purge: typed<PlanView>(plans.purge),
    purgeChanged: typed<PlanView>(plans.purgeChanged),
  },
  results: {
    declined: typed<RunOutcome>(results.declined),
    uninstallVerified: typed<RunOutcome>(results.uninstallVerified),
    uninstallFailed: typed<RunOutcome>(results.uninstallFailed),
    uninstallBlocked: typed<RunOutcome>(results.uninstallBlocked),
    cleanupPartial: typed<RunOutcome>(results.cleanupPartial),
    cleanupSkipped: typed<RunOutcome>(results.cleanupSkipped),
    restoreChanged: typed<RunOutcome>(results.restoreChanged),
    purgeSkipped: typed<RunOutcome>(results.purgeSkipped),
  },
  recovery: {
    journal: typed<RecoveryView>(recovery.journal),
    manifests: typed<RecoveryView>(recovery.manifests),
  },
  history: typed<HistoryView>(recovery.history),
  settings: {
    defaults: typed<Settings>(settings.defaults),
    change: typed<SettingsChange>(settings.change),
    changed: typed<Settings>(settings.changed),
  },
  about: typed<AboutInfo>(settings.about),
  aboutWithLinks: typed<AboutInfo>(settings.aboutWithLinks),
  document: typed<AboutDocument>(settings.document),
  updates: typed<UpdateState[]>(updates.states),
  errors: typed<IpcError[]>(errors.errors),
}
