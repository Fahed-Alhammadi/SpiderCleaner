/**
 * The sample backend must answer with the shapes of the contract: the screens are built against it in a
 * plain browser, so a field it invents or forgets would hide a mistake. Each answer is compared, key by key,
 * with the case of `contract/*.json` that the Rust tests produce.
 */
import { describe, expect, it } from 'vitest'
import { COMMANDS, MAX_PURGE_ITEMS, isIpcError, ipc as realIpc } from '../src/ipc'

let consentSeen: () => void = () => {}
import { createMockBackend, DPKG_REMOVAL_NOTED, dpkgRefusal } from '../src/mock/backend'
import { manySampleApps, sampleApps } from '../src/mock/sample'
import sample from '../contract/sample.json'
import iconsCase from '../contract/icons.json'
import sizesCase from '../contract/sizes.json'
import type { AppDataView, AppSizeView } from '../src/ipc'
import { fixtures } from './fixtures'

/** The names of the fields, through the whole value. Arrays are described by their first entry. */
function shape(value: unknown): unknown {
  if (Array.isArray(value)) return value.length === 0 ? [] : [shape(value[0])]
  if (value === null || typeof value !== 'object') return value === null ? 'null' : typeof value
  return Object.fromEntries(
    Object.entries(value as Record<string, unknown>)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([key, entry]) => [key, shape(entry)]),
  )
}

describe('the sample backend', () => {
  it('has every call of the contract', () => {
    const { ipc } = createMockBackend()
    expect(Object.keys(ipc).sort()).toEqual(Object.keys(realIpc).sort())
    expect(Object.keys(ipc)).toHaveLength(COMMANDS.length)
  })

  it('answers with the shapes of the contract cases through a whole flow', async () => {
    const { ipc } = createMockBackend()
    expect(shape(await ipc.appState())).toEqual(shape(fixtures.state.sample))
    const apps = await ipc.listApps()
    expect(shape(apps)).toEqual(shape(fixtures.apps))
    expect(apps.sample).toBe(true)

    // One that leaves something to choose in the sample system (contract/sample.json).
    const calendar = apps.apps.find((app) => app.name === 'Brightmere Calendar')!
    const plan = await ipc.planUninstall(calendar.key)
    expect(shape(plan)).toEqual(shape(fixtures.plans.uninstall))
    expect(plan.expiresAtMs - plan.createdAtMs).toBe(300_000)
    const done = await ipc.runPlan(plan.id)
    expect(shape(done)).toEqual(shape(fixtures.results.uninstallVerified))
    // A plan runs once.
    await expect(ipc.runPlan(plan.id)).rejects.toMatchObject({ code: 'unknown-plan' })

    const removals = await ipc.listRemovals()
    expect(shape(removals)).toEqual(shape(fixtures.removals))
    const scan = await ipc.scanLeftovers(removals.removed[0]!.job)
    expect(shape({ ...scan, candidates: [scan.candidates[0]] })).toEqual(shape({ ...fixtures.scan, candidates: [fixtures.scan.candidates[0]] }))
    // Only a verified cache starts out chosen, as in the contract.
    for (const c of scan.candidates) if (c.preselected) expect([c.selectable, c.category, c.class]).toEqual([true, 'cache', 'verified-transient'])

    // What cannot be chosen cannot be planned: the leftovers of an application whose identifier another
    // installed one starts with are all protected.
    const other = createMockBackend().ipc
    const notes = (await other.listApps()).apps.find((app) => app.name === 'Lumavane Notes')!
    await other.runPlan((await other.planUninstall(notes.key)).id)
    const protectedScan = await other.scanLeftovers((await other.listRemovals()).removed[0]!.job)
    expect(protectedScan.candidates.every((c) => !c.selectable && c.class === 'protected')).toBe(true)
    await expect(other.planCleanup(protectedScan.id, [protectedScan.candidates[0]!.id])).rejects.toMatchObject({ code: 'not-selectable' })
    await expect(ipc.planCleanup(scan.id, [])).rejects.toMatchObject({ code: 'nothing-selected' })
    await expect(ipc.planCleanup('00000000000000000000000000000000', ['x'])).rejects.toMatchObject({ code: 'unknown-scan' })

    const chosen = scan.candidates.filter((c) => c.selectable).map((c) => c.id)
    const cleanup = await ipc.planCleanup(scan.id, chosen)
    expect(shape(cleanup)).toEqual(shape(fixtures.plans.cleanup))
    const moved = await ipc.runPlan(cleanup.id)
    const expected = structuredClone(fixtures.results.cleanupPartial) as { result: { needsAttention: string[] } }
    expected.result.needsAttention = []
    expect(shape(moved)).toEqual(shape(expected))

    const recovery = await ipc.listRecovery()
    expect(shape(recovery.items[0])).toEqual(shape(fixtures.recovery.journal.items[0]))
    const ids = recovery.items.map((item) => item.item)
    expect(shape(await ipc.planRestore([ids[0]!]))).toEqual(shape(fixtures.plans.restore))
    expect(shape(await ipc.planPurge([ids[1]!]))).toEqual(shape(fixtures.plans.purge))
    await expect(ipc.planPurgeChanged([ids[1]!])).rejects.toMatchObject({ code: 'not-changed' })
    await expect(ipc.planRestore(['nope'])).rejects.toMatchObject({ code: 'unknown-item' })

    const history = await ipc.listHistory(10)
    expect(shape(history.jobs.at(-1))).toEqual(shape(fixtures.history.jobs.at(-1)))
    await expect(ipc.listHistory(0)).rejects.toMatchObject({ code: 'bad-argument' })

    expect(shape(await ipc.getSettings())).toEqual(shape(fixtures.settings.defaults))
    expect(await ipc.setSettings(fixtures.settings.change)).toEqual(fixtures.settings.changed)
    // As Rust since the repository exists: every link is listed and opens.
    expect({ ...(await ipc.aboutInfo()), year: 2026 }).toEqual(fixtures.aboutWithLinks)
    expect(shape(await ipc.aboutDocument('license'))).toEqual(shape(fixtures.document))
    expect((await ipc.aboutDocument('third-party')).document).toBe('third-party')
    expect(await ipc.openLink('help')).toBeNull()
    const off = createMockBackend({ links: false }).ipc
    expect({ ...(await off.aboutInfo()), year: 2026 }).toEqual(fixtures.about)
    await expect(off.openLink('help')).rejects.toMatchObject({ code: 'link-unavailable' })
    expect(await ipc.updateState()).toEqual(fixtures.updates[0])
    await expect(ipc.updateCheck()).rejects.toMatchObject({ code: 'update-unavailable' })
  })

  it('serves the icons of the sample system as Rust does, and never refuses one', async () => {
    const { readFileSync } = await import('node:fs')
    const text = async (blob: Blob | null) => (blob ? new TextDecoder().decode(new Uint8Array(await blob.arrayBuffer())) : null)
    const { ipc } = createMockBackend()
    const apps = (await ipc.listApps()).apps
    const icons = iconsCase.macos as Record<string, string | null>
    // Every application of the sample system is in the file the Rust side wrote, and the other way round.
    expect(apps.map((app) => app.key.id).sort()).toEqual(Object.keys(icons).sort())
    let drawn = 0
    for (const app of apps) {
      const icon = await ipc.appIcon(app.key)
      const told = icons[app.key.id]
      if (told === null) {
        expect(app.name).toBe('Maplewick Print Driver')
        expect(icon).toBeNull()
      } else if (told === 'self') {
        // The picture the app serves for its own row (src-tauri/src/icons.rs).
        expect(app.name).toBe('SpiderCleaner')
        expect(icon!.type).toBe('image/png')
        // The path in a variable: Vite would take a literal one here for a file of the page.
        const path = '../src-tauri/icons/128x128.png'
        const file = readFileSync(new URL(path, import.meta.url))
        expect(Buffer.from(await icon!.arrayBuffer()).equals(file)).toBe(true)
      } else {
        expect(icon!.type).toBe('image/svg+xml')
        expect(await text(icon)).toBe(told)
        expect(told).toMatch(/^<svg /)
        drawn += 1
      }
    }
    expect(drawn).toBe(apps.length - 2)

    // Nobody knows it: no icon, and no refusal.
    const unknown = { source: 'app-bundle', scope: 'current-user', id: 'com.example.nobody' } as const
    expect(await ipc.appIcon(unknown)).toBeNull()
    // Another source or scope is another application.
    const calendar = apps.find((app) => app.name === 'Brightmere Calendar')!
    expect(await ipc.appIcon({ ...calendar.key, scope: 'machine' })).toBeNull()

    // Uninstalled in this run: Rust read the icon once before the uninstall, so it is still served.
    const tasks = apps.find((app) => app.name === 'Brightmere Tasks')!
    await ipc.runPlan((await ipc.planUninstall(tasks.key)).id)
    expect((await ipc.listApps()).apps.map((app) => app.name)).not.toContain('Brightmere Tasks')
    expect(await text(await ipc.appIcon(tasks.key))).toBe(icons[tasks.key.id])
  })

  it('has no icon for an application removed before this run, and none without an engine but its own', async () => {
    // The removals of the contract cases are of an earlier run: icons are kept in memory only.
    const seeded = createMockBackend({ seeded: true }).ipc
    const removed = (await seeded.listRemovals()).removed
    expect(removed.length).toBeGreaterThan(0)
    for (const entry of removed) expect(await seeded.appIcon(entry.app)).toBeNull()

    const own = { source: 'app-bundle', scope: 'current-user', id: 'io.spidercleaner.desktop' } as const
    const notes = { source: 'app-bundle', scope: 'current-user', id: 'com.example.lumavane.notes' } as const
    for (const scenario of ['release', 'disk-full', 'sample-damaged'] as const) {
      const { ipc } = createMockBackend({ scenario })
      expect(await ipc.appIcon(notes), scenario).toBeNull()
      expect((await ipc.appIcon(own))!.type, scenario).toBe('image/png')
    }
  })

  it('serves the icons of the system it stands in for, and its own row on every system', async () => {
    for (const platform of ['macos', 'linux', 'windows'] as const) {
      const { ipc } = createMockBackend({ scenario: `system-${platform}` })
      const apps = (await ipc.listApps()).apps
      const own = apps.find((app) => app.name === 'SpiderCleaner')
      if (own) expect((await ipc.appIcon(own.key))!.type, platform).toBe('image/png')
      const icons = iconsCase[platform] as Record<string, string | null>
      let drawn = 0
      for (const app of apps) {
        const told = icons[app.key.id]
        const icon = await ipc.appIcon(app.key)
        if (typeof told === 'string' && told !== 'self') {
          expect(icon!.type).toBe('image/svg+xml')
          drawn += 1
        } else if (app !== own) expect(icon, `${platform} ${app.key.id}`).toBeNull()
      }
      // The stand-in for a real system has applications of its own: some carry the identifier of a sample.
      expect(drawn, platform).toBeGreaterThan(0)
    }
  })

  it('answers for the size of each sample application and for what it keeps exactly as Rust does', async () => {
    // contract/sizes.json is written by the Rust side from the sample system: what `app_size` and `app_data` answer.
    const told = sizesCase.macos as unknown as Record<string, { size: AppSizeView; data: AppDataView }>
    const { ipc } = createMockBackend()
    const { apps } = await ipc.listApps()
    expect(apps.map((app) => app.key.id).sort()).toEqual(Object.keys(told).sort())
    for (const app of apps) {
      expect(await ipc.appSize(app.key), app.name).toEqual(told[app.key.id]!.size)
      expect(await ipc.appData(app.key), app.name).toEqual(told[app.key.id]!.data)
    }
    expect(shape(await ipc.appSize(apps[0]!.key))).toEqual(shape(fixtures.size.measured))
    const byName = (name: string) => apps.find((app) => app.name === name)!
    // The three kinds of size, and the three things said about data.
    expect(await ipc.appSize(byName('Maplewick Print Driver').key)).toEqual(fixtures.size.notKnown)
    expect((await ipc.appSize(byName('Fennick Terminal').key)).complete).toBe(false)
    expect(await ipc.appData(byName('Fennick Terminal').key)).toEqual(fixtures.data.unsupported)
    expect(await ipc.appData(byName('SpiderCleaner').key)).toEqual(fixtures.data.unsupported)
    const kept = await ipc.appData(byName('Lumavane Notes').key)
    expect(shape(kept)).toEqual(shape({ ...fixtures.data.measured, places: [fixtures.data.measured.places[0]] }))
    expect(kept.places.length).toBeGreaterThan(1)

    // Nobody knows it: not known and gone, never a refusal. The same key in another scope is another application.
    const calendar = byName('Brightmere Calendar')
    for (const key of [{ ...calendar.key, id: 'com.example.nobody.knows' }, { ...calendar.key, scope: 'machine' as const }]) {
      expect(await ipc.appSize(key)).toEqual(fixtures.size.notKnown)
      expect(await ipc.appData(key)).toEqual(fixtures.data.gone)
    }
  })

  it('says "busy" for the data while a dialog is open or a job runs, and "gone" after the uninstall', async () => {
    const during: { data: AppDataView[]; size: AppSizeView[] } = { data: [], size: [] }
    const backend = createMockBackend({
      consent: async () => {
        during.data.push(await backend.ipc.appData(calendar.key))
        during.size.push(await backend.ipc.appSize(calendar.key))
        return true
      },
    })
    const { ipc } = backend
    const calendar = (await ipc.listApps()).apps.find((app) => app.name === 'Brightmere Calendar')!
    const measured = await ipc.appData(calendar.key)
    expect(measured.state).toBe('measured')
    const sized = await ipc.appSize(calendar.key)
    const plan = await ipc.planUninstall(calendar.key)
    // A plan that waits takes no slot.
    expect(await ipc.appData(calendar.key)).toEqual(measured)
    backend.events.onJobProgress(() => void ipc.appData(calendar.key).then((view) => during.data.push(view)))
    await ipc.runPlan(plan.id)
    // In the dialog and at every step of the job: nothing was measured. The size is still answered.
    expect(during.data.length).toBeGreaterThanOrEqual(3)
    for (const view of during.data) expect(view).toEqual(fixtures.data.busy)
    expect(during.size).toEqual([sized])
    // Uninstalled: no size, and nothing said about its data. Its leftovers are the business of the scan.
    expect(await ipc.appSize(calendar.key)).toEqual(fixtures.size.notKnown)
    expect(await ipc.appData(calendar.key)).toEqual(fixtures.data.gone)
  })

  it('knows no size and no data without an engine, and never refuses the question', async () => {
    const notes = fixtures.apps.apps[0]!.key
    for (const scenario of ['release', 'sample-damaged', 'disk-full'] as const) {
      const { ipc } = createMockBackend({ scenario })
      expect(await ipc.appSize(notes), scenario).toEqual(fixtures.size.notKnown)
      expect(await ipc.appData(notes), scenario).toEqual(fixtures.data.gone)
    }
  })

  it('has sizes and data in the stand-ins for a real system that fit the rules of that system', async () => {
    const read = async (scenario: 'system-macos' | 'system-linux' | 'system-windows') => {
      const { ipc } = createMockBackend({ scenario })
      const { apps } = await ipc.listApps()
      return Promise.all(apps.map(async (app) => ({ app, size: await ipc.appSize(app.key), data: await ipc.appData(app.key) })))
    }
    const sum = (data: AppDataView) => data.places.reduce((total, place) => total + (place.bytes ?? 0), 0)

    // macOS: every bundle has a size. Data only for a bundle, never for a package, a cask or SpiderCleaner itself.
    const mac = await read('system-macos')
    for (const { app, size, data } of mac) {
      expect(size.bytes, app.name).toBeGreaterThan(0)
      const speaks = app.key.source === 'app-bundle' && app.name !== 'SpiderCleaner'
      expect(data.state, app.name).toBe(speaks ? 'measured' : 'unsupported')
      expect(data.totalBytes, app.name).toBe(sum(data))
      expect(data.complete, app.name).toBe(data.places.every((place) => place.bytes !== null))
      for (const place of data.places) expect(place.displayPath, app.name).toContain(`/${app.key.id}`)
    }
    // One place that was not measured (the closed Containers folder), and one application that keeps nothing.
    expect(mac.filter(({ data }) => !data.complete).map(({ app }) => app.name)).toEqual(['Lumavane Notes'])
    expect(mac.filter(({ data }) => data.state === 'measured' && data.places.length === 0)).toHaveLength(1)
    expect(mac.filter(({ size }) => !size.complete)).toHaveLength(1)

    // Linux: a package and a Flatpak have a size, a snap has none. Data only for a Flatpak.
    const linux = await read('system-linux')
    for (const { app, size, data } of linux) {
      if (app.key.source === 'snap') expect(size, app.name).toEqual(fixtures.size.notKnown)
      else expect(size.bytes, app.name).toBeGreaterThan(0)
      expect(data.state, app.name).toBe(app.key.source === 'flatpak' ? 'measured' : 'unsupported')
      for (const place of data.places) expect(place.displayPath).toBe(`~/.var/app/${app.key.id}`)
    }
    expect(linux.filter(({ data }) => data.places.length > 0).map(({ app }) => app.name)).toEqual(['Brightmere Calendar'])

    // Windows: the size the installer recorded, and some recorded none. Nothing is said about data.
    const windows = await read('system-windows')
    expect(windows.filter(({ size }) => size.bytes === null).length).toBeGreaterThanOrEqual(2)
    expect(windows.filter(({ size }) => size.bytes !== null).length).toBeGreaterThanOrEqual(5)
    for (const { app, size, data } of windows) {
      expect(size.complete, app.name).toBe(true)
      expect(data, app.name).toEqual(fixtures.data.unsupported)
    }
  })

  it('rejects with the error shape of the contract', async () => {
    const { ipc } = createMockBackend({ scenario: 'release' })
    const error = await ipc.listApps().catch((e: unknown) => e)
    expect(isIpcError(error)).toBe(true)
    expect(shape(error)).toEqual(shape(fixtures.errors.find((e) => e.code === 'unavailable')))
    expect(shape(await ipc.appState())).toEqual(shape(fixtures.state.unavailableRelease))
  })

  it('plays a start on a full disk as Rust tells it: its own reason, no engine, no reset', async () => {
    const { ipc } = createMockBackend({ scenario: 'disk-full' })
    expect(await ipc.appState()).toEqual(fixtures.state.unavailableDiskFull)
    expect(await ipc.refreshState()).toEqual(fixtures.state.unavailableDiskFull)
    await expect(ipc.listApps()).rejects.toMatchObject({ code: 'unavailable' })
    await expect(ipc.listRecovery()).rejects.toMatchObject({ code: 'unavailable' })
    // A call that comes from no button is refused too, as in Rust (`sample_build` in core_state.rs).
    await expect(ipc.resetSampleData()).rejects.toMatchObject({ code: 'sample-only' })
    await expect(ipc.samplePlayRestart()).rejects.toMatchObject({ code: 'sample-only' })
    expect(await ipc.appState()).toEqual(fixtures.state.unavailableDiskFull)
  })

  it('answers the two sample commands without an engine as Rust does', async () => {
    // A build that may not act: no sample data at all.
    const release = createMockBackend({ scenario: 'release' }).ipc
    await expect(release.resetSampleData()).rejects.toMatchObject({ code: 'sample-only' })
    await expect(release.samplePlayRestart()).rejects.toMatchObject({ code: 'sample-only' })
    // A damaged test folder: sample data without an engine. Nothing can be played, a reset is the cure.
    const damaged = createMockBackend({ scenario: 'sample-damaged' }).ipc
    await expect(damaged.samplePlayRestart()).rejects.toMatchObject({ code: 'unavailable' })
  })

  it('plays a removal that dpkg refused with the words of the Linux adapter, line by line', async () => {
    // The note is the adapter's own sentence: read it from the Rust source, where it is written over three lines.
    const { readFileSync } = await import('node:fs')
    const { join } = await import('node:path')
    // The tests run in `desktop/`.
    const rust = readFileSync(join(process.cwd(), '..', 'crates', 'adapter-linux', 'src', 'adapter.rs'), 'utf8')
    const joined = rust.replace(/\\\n\s*/g, '').replace(/\\"/g, '"')
    expect(joined).toContain(`"${DPKG_REMOVAL_NOTED}"`)
    expect(joined).toContain('"{tool} ended with an error."')

    const { ipc } = createMockBackend({ scenario: 'system-linux', fails: 'lumavane-notes' })
    const key = (await ipc.listApps()).apps.find((app) => app.key.id === 'lumavane-notes')!.key
    const plan = await ipc.planUninstall(key, { removeSystemSettings: false })
    const outcome = await ipc.runPlan(plan.id)
    if (outcome.status !== 'finished' || outcome.result.kind !== 'uninstall') throw new Error('not an uninstall result')
    expect(shape(outcome)).toEqual(shape(fixtures.results.uninstallFailed))
    expect(outcome.result.verifiedRemoved).toBe(false)
    const native = outcome.result.native
    if (native?.outcome !== 'failed') throw new Error('not a failure')
    expect(native.exitCode).toBe(1)
    expect(native.message).toBe(dpkgRefusal('lumavane-notes'))
    // The adapter puts the note on the first line, so a long output cannot push it out, and keeps dpkg's lines.
    const lines = native.message.split('\n')
    expect(lines[0]).toBe(`dpkg ended with an error. ${DPKG_REMOVAL_NOTED}`)
    expect(lines.length).toBeGreaterThan(3)
    expect(native.message.length).toBeLessThanOrEqual(2000)
    // The package is still listed, and nothing of it is offered as a leftover.
    expect((await ipc.listApps()).apps.map((app) => app.key.id)).toContain('lumavane-notes')
    expect((await ipc.listRemovals()).removed).toEqual([])
    // Only a package fails with these words. The sample system keeps its own.
    const sampleSide = createMockBackend({ fails: 'com.example.lumavane.notes' })
    const samplePlan = await sampleSide.ipc.planUninstall(sampleApps()[0]!.key, { removeSystemSettings: false })
    const sampleOutcome = await sampleSide.ipc.runPlan(samplePlan.id)
    expect(sampleOutcome).toMatchObject({ result: { native: { outcome: 'failed', message: 'exit code 1' } } })
  })

  it('refuses every change while the window only reads or the journal is damaged', async () => {
    const readOnly = createMockBackend({ scenario: 'read-only' }).ipc
    const app = (await readOnly.listApps()).apps[0]!
    const plan = await readOnly.planUninstall(app.key)
    await expect(readOnly.runPlan(plan.id)).rejects.toMatchObject({ code: 'busy' })
    expect((await readOnly.listApps()).apps).toContainEqual(app)

    const damaged = createMockBackend({ scenario: 'journal-damaged' }).ipc
    await expect(damaged.planUninstall(app.key)).rejects.toMatchObject({ code: 'journal-damaged', detail: '12' })
    expect((await damaged.listRecovery()).source).toBe('manifests')
  })

  it('runs the updater of a release build only when asked, and never restarts by itself', async () => {
    const { ipc, events } = createMockBackend({ scenario: 'release' })
    const seen: string[] = []
    await events.onUpdateState((update) => seen.push(update.state))
    expect((await ipc.updateState()).state).toBe('idle')
    await expect(ipc.updateRestart()).rejects.toMatchObject({ code: 'update-not-ready' })
    await ipc.setSettings({ automaticUpdates: false })
    // As Rust: the call answers at once, and the end of the check comes with the event.
    expect((await ipc.updateCheck()).state).toBe('checking')
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect((await ipc.updateState()).state).toBe('available')
    await ipc.updateDownload()
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect((await ipc.updateState()).state).toBe('ready')
    expect(seen.filter((state, i) => state !== seen[i - 1])).toEqual(['checking', 'available', 'downloading', 'ready'])
  })

  it('shows no job while its dialog is open, as Rust does, and one after the yes', async () => {
    let answer!: (yes: boolean) => void
    const asked = new Promise<void>((seen) => {
      consentSeen = seen
    })
    const { ipc, events } = createMockBackend({
      consent: () => {
        consentSeen()
        return new Promise<boolean>((resolve) => (answer = resolve))
      },
    })
    const states: (string | null)[] = []
    await events.onAppState((state) => states.push(state.job ? `${state.job.kind}/${state.job.stage ?? 'no stage'}` : null))
    const app = (await ipc.listApps()).apps[0]!
    const plan = await ipc.planUninstall(app.key)
    const run = ipc.runPlan(plan.id)
    await asked
    // The dialog is open: the slot is taken, the state has no job, and nothing was announced.
    expect((await ipc.appState()).job).toBeNull()
    expect(states).toEqual([])
    await expect(ipc.planUninstall(app.key)).rejects.toMatchObject({ code: 'job-running' })
    await expect(ipc.resetSampleData()).rejects.toMatchObject({ code: 'job-running' })
    expect(await ipc.cancelJob()).toBe(false)
    answer(true)
    await run
    // After the yes: the job without a stage, and at the end no job.
    expect(states[0]).toBe('uninstall/no stage')
    expect(states.at(-1)).toBeNull()
  })

  it('announces nothing for a dialog that was answered with no, and invents no job for a reset', async () => {
    const { ipc, events } = createMockBackend({ consent: () => false })
    const states: unknown[] = []
    await events.onAppState((state) => states.push(state.job))
    const app = (await ipc.listApps()).apps[0]!
    const plan = await ipc.planUninstall(app.key)
    expect(await ipc.runPlan(plan.id)).toEqual({ status: 'declined', plan: plan.id })
    expect(await ipc.resetSampleData()).toEqual({ status: 'declined' })
    expect(states).toEqual([])
    // A journal that is whole needs no new one: nothing is asked, the answer is the state.
    expect((await ipc.rebuildJournal()).status).toBe('done')
  })

  it('refuses a delete of more items than its dialog names, and names the items of a job in the history', async () => {
    const { ipc } = createMockBackend({ seeded: true })
    const many = Array.from({ length: MAX_PURGE_ITEMS + 1 }, (_, n) => n.toString(16).padStart(32, '0'))
    for (const plan of [ipc.planPurge, ipc.planPurgeChanged]) {
      await expect(plan(many)).rejects.toMatchObject({ code: 'too-many-items', detail: String(MAX_PURGE_ITEMS) })
    }
    const item = (await ipc.listRecovery()).items.find((entry) => entry.state === 'committed')!
    const restore = await ipc.planRestore([item.item])
    await ipc.runPlan(restore.id)
    const job = (await ipc.listHistory(1)).jobs[0]!
    // A restore names no application in its plan. The history names the one its item belongs to.
    expect(job.kind).toBe('restore')
    expect(job.app?.key).toEqual(item.app)
    expect(job.actions.map((action) => action.displayPath)).toEqual([item.displayPath])
  })

  it('shows for each sample application the leftovers the sample system of the Rust side has', async () => {
    // contract/sample.json is written from the sample system of a development run, and a Rust test holds it to
    // that. The pictures of the README and the website are drawn from this backend, so they show what the app shows.
    for (const [id, expected] of Object.entries(sample.macos)) {
      const { ipc } = createMockBackend()
      const app = (await ipc.listApps()).apps.find((entry) => entry.key.id === id)
      expect(app, id).toBeTruthy()
      const done = await ipc.runPlan((await ipc.planUninstall(app!.key)).id)
      expect(done.status === 'finished' && done.result.kind === 'uninstall' && done.result.verifiedRemoved, id).toBe(true)
      const scan = await ipc.scanLeftovers((await ipc.listRemovals()).removed[0]!.job)
      expect(scan.candidates.map(({ id: _random, ...rest }) => rest), id).toEqual(expected.candidates)
      expect(new Set(scan.candidates.map((c) => c.id)).size).toBe(scan.candidates.length)
      expect(scan.outside).toEqual(expected.outside)
    }
    // The application of the pictures: two caches chosen as the app starts, as in screenshots/desktop.
    const calendar = sample.macos['com.example.brightmere.calendar'].candidates
    expect(calendar.filter((c) => c.preselected).map((c) => [c.displayPath, c.bytes])).toEqual([
      ['~/Library/Caches/com.example.brightmere.calendar', 77824],
      ['~/Library/HTTPStorages/com.example.brightmere.calendar', 77824],
    ])
  })

  it('calls a move that was skipped "skipped", in the answer and in the history, and puts nothing in recovery', async () => {
    const backend = createMockBackend()
    const { ipc } = backend
    const app = (await ipc.listApps()).apps.find((entry) => entry.name === 'Brightmere Calendar')!
    await ipc.runPlan((await ipc.planUninstall(app.key)).id)
    const scan = await ipc.scanLeftovers((await ipc.listRemovals()).removed[0]!.job)
    const cache = scan.candidates.find((c) => c.preselected)!
    backend.markInUse(cache.displayPath)
    const done = await ipc.runPlan((await ipc.planCleanup(scan.id, [cache.id])).id)
    expect(shape(done)).toEqual(shape(fixtures.results.cleanupSkipped))
    if (done.status !== 'finished' || done.result.kind !== 'cleanup') throw new Error('not a cleanup')
    expect([done.result.outcome, done.result.done]).toEqual(['skipped', 0])
    expect(done.result.actions[0]).toMatchObject({ result: 'skipped', reason: { kind: 'skip', code: 'in-use' } })
    expect((await ipc.listRecovery()).items).toEqual([])
    const job = (await ipc.listHistory(1)).jobs[0]!
    expect([job.kind, job.outcome, job.actions[0]!.result, job.actions[0]!.reason]).toEqual(['cleanup', 'skipped', 'skipped', 'in-use'])
    // Some moved and some skipped is "partial", as before.
    const other = scan.candidates.filter((c) => c.selectable && c.id !== cache.id)[0]!
    const again = await ipc.scanLeftovers(scan.removal)
    const ids = [cache, other].map((wanted) => again.candidates.find((c) => c.displayPath === wanted.displayPath)!.id)
    const partly = await ipc.runPlan((await ipc.planCleanup(again.id, ids)).id)
    expect(partly.status === 'finished' && partly.result.outcome).toBe('partial')
  })

  it('uses only made-up applications, each with its own key', () => {
    for (const list of [sampleApps(), manySampleApps(300)]) {
      const keys = list.map((app) => `${app.key.source}/${app.key.scope}/${app.key.id}`)
      expect(new Set(keys).size).toBe(list.length)
    }
    expect(manySampleApps(300)).toHaveLength(300)
  })
})
