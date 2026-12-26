import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn())
const listen = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen }))

import * as api from '../src/ipc'
import commands from '../contract/commands.json'
import enums from '../contract/enums.json'
import sample from '../contract/sample.json'
import sizes from '../contract/sizes.json'
import words from '../contract/words.json'
import { formatBytes } from '../src/format'
import { t } from '../src/text'
import { fixtures } from './fixtures'

/** The lists of `ipc.ts` under the names `contract/enums.json` gives them. */
const lists: Record<keyof typeof enums, readonly string[]> = {
  platform: api.PLATFORMS,
  installSource: api.INSTALL_SOURCES,
  scope: api.SCOPES,
  installedFor: api.INSTALLED_FOR,
  blockReason: api.BLOCK_REASONS,
  category: api.CATEGORIES,
  classification: api.CLASSIFICATIONS,
  identityProof: api.IDENTITY_PROOFS,
  rootKind: api.ROOT_KINDS,
  contradiction: api.CONTRADICTIONS,
  objectKind: api.OBJECT_KINDS,
  placeId: api.PLACE_IDS,
  outsideReason: api.OUTSIDE_REASONS,
  skipReason: api.SKIP_REASONS,
  notRemoved: api.NOT_REMOVED,
  planKind: api.PLAN_KINDS,
  planState: api.PLAN_STATES,
  jobKind: api.JOB_KINDS,
  jobState: api.JOB_STATES,
  jobOutcome: api.JOB_OUTCOMES,
  stage: api.STAGES,
  actionKind: api.ACTION_KINDS,
  actionOutcome: api.ACTION_OUTCOMES,
  entryState: api.ENTRY_STATES,
  unavailableReason: api.UNAVAILABLE_REASONS,
  readOnlyReason: api.READ_ONLY_REASONS,
  uninstallMethod: api.UNINSTALL_METHODS,
  elevation: api.ELEVATIONS,
  accessGap: api.ACCESS_GAPS,
  dataState: api.DATA_STATES,
  navTarget: api.NAV_TARGETS,
  appearance: api.APPEARANCES,
  linkId: api.LINK_IDS,
  documentId: api.DOCUMENT_IDS,
  updateStep: api.UPDATE_STEPS,
  updateUnsupportedReason: api.UPDATE_UNSUPPORTED_REASONS,
  errorCode: api.ERROR_CODES,
}

describe('the contract with the Rust side', () => {
  beforeEach(() => {
    invoke.mockReset()
    listen.mockReset()
  })

  it('has the commands and events of contract/commands.json', () => {
    expect([...api.COMMANDS]).toEqual(commands.commands)
    expect([...api.EVENTS]).toEqual(commands.events)
  })

  it('has every list of values of contract/enums.json, value for value', () => {
    expect(Object.keys(lists).sort()).toEqual(Object.keys(enums).sort())
    for (const [name, values] of Object.entries(lists)) {
      expect([...values], name).toEqual(enums[name as keyof typeof enums])
    }
  })

  it('listens to exactly the events of the contract and hands on the payload', async () => {
    listen.mockResolvedValue(() => {})
    const seen: unknown[] = []
    for (const subscribe of Object.values(api.events)) await subscribe((payload: unknown) => seen.push(payload))
    expect(listen.mock.calls.map(([name]) => name as string)).toEqual(commands.events)
    const payloads = [fixtures.state.running, fixtures.state.jobProgress, fixtures.updates[0], fixtures.state.navigate]
    listen.mock.calls.forEach(([, handler], i) => (handler as (e: { payload: unknown }) => void)({ payload: payloads[i] }))
    expect(seen).toEqual(payloads)
  })

  it('knows a refused call by its code', () => {
    for (const error of fixtures.errors) {
      expect(api.isIpcError(error)).toBe(true)
      expect(api.ERROR_CODES).toContain(error.code)
    }
    expect(api.isIpcError('app_state not allowed')).toBe(false)
    expect(api.isIpcError({ code: 'made-up', message: 'x', detail: null })).toBe(false)
    expect(api.isIpcError(null)).toBe(false)
  })

  it('uses only listed values in the cases the screens are tested with', () => {
    const { state, apps, scan, plans, results, recovery, history, updates } = fixtures
    for (const s of [
      state.sample,
      state.running,
      state.readOnly,
      state.unavailableRelease,
      state.unavailableDamaged,
      state.unavailableDiskFull,
      state.system,
      state.systemWindows,
    ]) {
      if (s.engine.mode === 'unavailable') expect(api.UNAVAILABLE_REASONS).toContain(s.engine.reason)
      else expect(api.PLATFORMS).toContain(s.engine.platform)
      if (s.job) {
        expect(api.JOB_KINDS).toContain(s.job.kind)
        if (s.job.stage) expect(api.STAGES).toContain(s.job.stage)
      }
    }
    for (const app of [...apps.apps, ...fixtures.appsWindowsMsi.apps]) {
      expect(api.INSTALL_SOURCES).toContain(app.key.source)
      expect(api.SCOPES).toContain(app.key.scope)
      for (const blocker of app.blockers) expect(api.BLOCK_REASONS).toContain(blocker)
      if (app.installedFor !== null) expect(api.INSTALLED_FOR).toContain(app.installedFor)
    }
    // An application that is not installed for this user is never offered.
    for (const app of fixtures.appsWindowsMsi.apps) {
      if (app.installedFor === 'not-this-user') expect(app.blockers.length).toBeGreaterThan(0)
    }
    expect(fixtures.plans.uninstallMsiOwn.preview).toMatchObject({ installedFor: 'this-user', elevation: 'none' })
    for (const c of scan.candidates) {
      expect(api.CATEGORIES).toContain(c.category)
      expect(api.CLASSIFICATIONS).toContain(c.class)
      expect(api.OBJECT_KINDS).toContain(c.kind)
      expect(api.IDENTITY_PROOFS).toContain(c.evidence.identity)
      expect(api.ROOT_KINDS).toContain(c.evidence.root)
      for (const x of c.evidence.contradictions) expect(api.CONTRADICTIONS).toContain(x)
      if (c.place) expect(api.PLACE_IDS).toContain(c.place)
      if (c.blocked) expect(api.SKIP_REASONS).toContain(c.blocked)
      // Only a verified cache starts out selected, and only what can be chosen.
      if (c.preselected) expect([c.selectable, c.category, c.class]).toEqual([true, 'cache', 'verified-transient'])
    }
    // What a real system adds: reasons, a method, a preview, a place that could not be read.
    for (const detail of Object.values(fixtures.detail)) {
      if (detail.method) expect(api.UNINSTALL_METHODS).toContain(detail.method)
      for (const reason of detail.readOnly) {
        if (typeof reason === 'object') expect(api.BLOCK_REASONS).toContain(reason.denied)
        else expect(api.READ_ONLY_REASONS).toContain(reason)
      }
      // Offered with a method, or listed only with a reason. The made-up system says neither.
      expect(detail.method !== null && detail.readOnly.length > 0).toBe(false)
    }
    for (const place of fixtures.scanUnreadable.unreadable) expect(api.PLACE_IDS).toContain(place.place)
    expect(api.ACCESS_GAPS).toContain(fixtures.scanUnreadable.accessGap)
    const preview = plans.uninstallApt.preview!
    expect(api.UNINSTALL_METHODS).toContain(preview.method)
    expect(api.ELEVATIONS).toContain(preview.elevation)
    for (const plan of Object.values(plans)) {
      expect(api.PLAN_KINDS).toContain(plan.kind)
      expect(plan.expiresAtMs - plan.createdAtMs).toBe(300_000)
      for (const action of plan.actions) expect(api.ACTION_KINDS).toContain(action.type)
    }
    for (const outcome of Object.values(results)) {
      if (outcome.status !== 'finished') continue
      const result = outcome.result
      expect(api.JOB_OUTCOMES).toContain(result.outcome)
      if (result.kind === 'uninstall') {
        // "Verified removed" is said only with the proof, never from what the uninstaller claimed.
        expect(result.verifiedRemoved).toBe(result.verifiedAtMs !== null)
        if (result.verifiedRemoved) expect(result.reason).toBeNull()
      } else {
        for (const action of result.actions) {
          expect(api.ACTION_KINDS).toContain(action.action)
          expect(api.ACTION_OUTCOMES).toContain(action.result)
        }
      }
    }
    for (const view of Object.values(recovery)) {
      for (const item of view.items) expect(api.ENTRY_STATES).toContain(item.state)
    }
    for (const job of history.jobs) {
      expect(api.JOB_KINDS).toContain(job.kind)
      expect(api.JOB_STATES).toContain(job.state)
      if (job.outcome) expect(api.JOB_OUTCOMES).toContain(job.outcome)
    }
    // One case for every state of the updater.
    const states = new Set(updates.map((u) => u.state))
    expect([...states].sort()).toEqual(
      ['available', 'checking', 'downloading', 'failed', 'idle', 'ready', 'unsupported', 'up-to-date'].sort(),
    )
  })

  it('writes a size exactly as the native dialog does, never rounded up', () => {
    // The same cases hold `size_text` of the Rust side, which writes the dialogs.
    expect(words.sizes.length).toBeGreaterThanOrEqual(10)
    for (const [bytes, text] of words.sizes as [number, string][]) expect(formatBytes(bytes), String(bytes)).toBe(text)
    // The case that was seen on Windows: 370.2 kB in the dialog and 370.3 kB in the list for one folder.
    expect(formatBytes(370_250)).toBe('370.2 kB')
    expect(formatBytes(370_299)).toBe('370.2 kB')
  })

  it('names a source and a scope in the words of the native dialog', () => {
    // One place for the words: the window reads them from the file, and a Rust test holds the dialog to it.
    expect(Object.keys(words.source)).toEqual([...api.INSTALL_SOURCES])
    expect(Object.keys(words.scope)).toEqual([...api.SCOPES])
    for (const source of api.INSTALL_SOURCES) expect(t.source[source]).toBe(words.source[source])
    for (const scope of api.SCOPES) expect(t.scope[scope]).toBe(words.scope[scope])
    // For whom, where the system's own records know better than the place of the entry. One wording for "this user".
    expect(Object.keys(words.installedFor)).toEqual([...api.INSTALLED_FOR])
    for (const value of api.INSTALLED_FOR) expect(t.installedFor[value]).toBe(words.installedFor[value])
    expect(t.installedFor['this-user']).toBe(t.scope['current-user'])
    expect(t.source['uninstall-entry']).toBe('Installed program')
  })

  it('uses only listed values in the leftovers of the sample system', () => {
    const apps = Object.entries(sample.macos)
    expect(apps.length).toBeGreaterThanOrEqual(5)
    for (const [id, { candidates, outside }] of apps) {
      // Every sample identifier is under a domain reserved for examples, or is no domain at all.
      expect(id.startsWith('com.example.') || !id.includes('.'), id).toBe(true)
      expect(outside).toEqual([])
      for (const c of candidates as unknown as Omit<api.CandidateView, 'id'>[]) {
        expect('id' in c).toBe(false)
        expect(api.CATEGORIES).toContain(c.category)
        expect(api.CLASSIFICATIONS).toContain(c.class)
        expect(api.OBJECT_KINDS).toContain(c.kind)
        expect(api.IDENTITY_PROOFS).toContain(c.evidence.identity)
        expect(api.ROOT_KINDS).toContain(c.evidence.root)
        for (const x of c.evidence.contradictions) expect(api.CONTRADICTIONS).toContain(x)
        if (c.place) expect(api.PLACE_IDS).toContain(c.place)
        expect(c.displayPath.startsWith('~/Library/')).toBe(true)
        if (c.preselected) expect([c.selectable, c.category, c.class]).toEqual([true, 'cache', 'verified-transient'])
      }
    }
  })

  it('has a size that is a number or not known, and data whose places are texts and numbers only', () => {
    const { size, data } = fixtures
    expect(size.measured).toEqual({ bytes: 148312774, complete: true })
    expect(size.incomplete.complete).toBe(false)
    // Not known is null, never zero. It is no lower bound.
    expect(size.notKnown).toEqual({ bytes: null, complete: true })
    expect(Object.keys(data).sort()).toEqual(['busy', 'gone', 'measured', 'nothingKept', 'unsupported'])
    for (const view of Object.values(data)) {
      expect(api.DATA_STATES).toContain(view.state)
      expect(Object.keys(view).sort()).toEqual(['complete', 'places', 'state', 'totalBytes'])
      // Only a measurement names places. The sum is the sum of the sizes that are known.
      if (view.state !== 'measured') expect(view).toEqual({ state: view.state, places: [], totalBytes: 0, complete: true })
      expect(view.totalBytes).toBe(view.places.reduce((sum, place) => sum + (place.bytes ?? 0), 0))
      // Nothing a plan or a move could use: no path in parts, no identity, no ID to send back.
      for (const place of view.places) expect(Object.keys(place).sort()).toEqual(['bytes', 'displayPath', 'entries'])
      if (view.places.some((place) => place.bytes === null)) expect(view.complete).toBe(false)
    }
  })

  it('has the sizes of the sample system for each platform, in listed values only', () => {
    expect(Object.keys(sizes).sort()).toEqual([...api.PLATFORMS].sort())
    for (const [platform, apps] of Object.entries(sizes)) {
      const entries = Object.entries(apps as Record<string, { size: api.AppSizeView; data: api.AppDataView }>)
      expect(entries.length, platform).toBeGreaterThanOrEqual(13)
      // One application without a size and one whose size is a lower bound, on every platform.
      expect(entries.filter(([, { size }]) => size.bytes === null), platform).toHaveLength(1)
      expect(entries.filter(([, { size }]) => !size.complete), platform).toHaveLength(1)
      for (const [id, { size, data }] of entries) {
        if (size.bytes !== null) expect(size.bytes, id).toBeGreaterThan(0)
        expect(api.DATA_STATES).toContain(data.state)
        expect(['measured', 'unsupported'], id).toContain(data.state)
        // The sum adds up the sizes that are known, and it is a lower bound when one is not.
        expect(data.totalBytes, id).toBe(data.places.reduce((sum, place) => sum + (place.bytes ?? 0), 0))
        if (data.places.some((place) => place.bytes === null)) expect(data.complete, id).toBe(false)
        if (data.state !== 'measured') expect(data, id).toEqual({ state: data.state, places: [], totalBytes: 0, complete: true })
        for (const place of data.places) {
          // A place carries the exact identifier of its application, below the home folder.
          expect(place.displayPath.startsWith('~'), place.displayPath).toBe(true)
          expect(place.displayPath, place.displayPath).toContain(id)
          expect(Object.keys(place).sort()).toEqual(['bytes', 'displayPath', 'entries'])
        }
      }
      // Windows programs have no folder that provably belongs to them: nothing is said for any.
      if (platform === 'windows') expect(entries.filter(([, { data }]) => data.state !== 'unsupported')).toEqual([])
    }
  })

  it('sends IDs and choices, never a plan, a scan or a path', async () => {
    invoke.mockResolvedValue(null)
    const plan = fixtures.plans.cleanup
    await api.ipc.appDetail(fixtures.apps.apps[0]!.key)
    await api.ipc.appIcon(fixtures.apps.apps[0]!.key)
    await api.ipc.appSize(fixtures.apps.apps[0]!.key)
    await api.ipc.appData(fixtures.apps.apps[0]!.key)
    await api.ipc.planUninstall(fixtures.apps.apps[0]!.key)
    await api.ipc.planUninstall(fixtures.apps.apps[0]!.key, { removeSystemSettings: true })
    await api.ipc.scanLeftovers(fixtures.removals.removed[0]!.job)
    await api.ipc.planCleanup(fixtures.scan.id, [fixtures.scan.candidates[0]!.id])
    await api.ipc.planRestore(['00000000000000000000000000000031'])
    await api.ipc.planPurge(['00000000000000000000000000000031'])
    await api.ipc.planPurgeChanged(['00000000000000000000000000000032'])
    await api.ipc.runPlan(plan.id)
    await api.ipc.discardPlan(plan.id)
    await api.ipc.listHistory(50)
    await api.ipc.setSettings(fixtures.settings.change)
    await api.ipc.aboutDocument('license')
    await api.ipc.openLink('help')
    await api.ipc.openSettings('mac-full-disk-access')
    const notes = { source: 'app-bundle', scope: 'current-user', id: 'com.example.lumavane.notes' }
    expect(invoke.mock.calls).toEqual([
      ['app_detail', { app: notes }],
      ['app_icon', { app: notes }],
      // A key and nothing else: no path to measure ever comes from the window.
      ['app_size', { app: notes }],
      ['app_data', { app: notes }],
      // The one choice of an uninstall is a yes or no. "No" when the screen says nothing.
      ['plan_uninstall', { app: notes, options: { removeSystemSettings: false } }],
      ['plan_uninstall', { app: notes, options: { removeSystemSettings: true } }],
      ['scan_leftovers', { removal: '00000000000000000000000000000011' }],
      ['plan_cleanup', { scan: '00000000000000000000000000000041', candidates: ['00000000000000000000000000000051'] }],
      ['plan_restore', { items: ['00000000000000000000000000000031'] }],
      ['plan_purge', { items: ['00000000000000000000000000000031'] }],
      ['plan_purge_changed', { items: ['00000000000000000000000000000032'] }],
      ['run_plan', { plan: '00000000000000000000000000000022' }],
      ['discard_plan', { plan: '00000000000000000000000000000022' }],
      ['list_history', { limit: 50 }],
      ['set_settings', { change: { automaticUpdates: false, appearance: 'dark' } }],
      ['about_document', { document: 'license' }],
      ['open_link', { link: 'help' }],
      // The name of a permission. The address stays in Rust.
      ['open_settings', { gap: 'mac-full-disk-access' }],
    ])
  })
})
