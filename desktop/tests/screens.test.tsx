import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { AppsView, RunOutcome } from '../src/ipc'
import { t } from '../src/text'
import { PathText } from '../src/ui'
import { fixtures } from './fixtures'
import { aPath, errorCase, internalError, pending, renderApp } from './helpers'

afterEach(cleanup)

const open = (label: string) => fireEvent.click(screen.getByRole('button', { name: label }))
const button = (name: string | RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement
const bodyRows = (container: HTMLElement) => [...container.querySelectorAll('tbody tr')]

describe('Applications', () => {
  it('lists name, publisher, version, source and the first blocker, by name', async () => {
    const { container } = renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table', { name: 'Installed applications' })
    expect(screen.getByText('3 applications')).toBeTruthy()
    const rows = () => bodyRows(container).map((row) => [...row.children].map((cell) => cell.textContent))
    // The answer names them in the order of the system's records. The list is by name.
    expect(fixtures.apps.apps.map((app) => app.name)).toEqual(['Lumavane Notes', 'Ironbriar Shield', 'Fennick Terminal'])
    // The size of a row arrives after the list. No size is known here (tests/app-size.test.tsx has the others).
    await waitFor(() => expect(rows().map((row) => row[3])).toEqual(['Not known', 'Not known', 'Not known']))
    expect(rows()).toEqual([
      ['Fennick TerminalPublisher not known', '', 'Homebrew', 'Not known', ''],
      ['Ironbriar ShieldIronbriar Security', '11.4', 'Installer package, All users', 'Not known', 'Security product'],
      ['Lumavane NotesLumavane Labs', '4.2.1', 'Application bundle', 'Not known', ''],
    ])
    expect(container.querySelector('thead')!.textContent).toBe('NameVersionSourceSizeStatus')
  })

  it('shows placeholders while loading, then an error with "Try again", and keeps no stale claim', async () => {
    const first = pending<AppsView>()
    const { ipc, container } = renderApp({}, (fake) => fake.listApps.mockReturnValueOnce(first.promise))
    await waitFor(() => expect(ipc.listApps).toHaveBeenCalled())
    expect(container.querySelector('[aria-busy="true"]')).toBeTruthy()
    expect(container.querySelector('table')).toBeNull()
    first.reject(internalError)
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(t.errors.byCode.internal)
    ipc.listApps.mockResolvedValue(fixtures.apps)
    fireEvent.click(within(alert).getByRole('button', { name: 'Try again' }))
    expect(await screen.findByText('Lumavane Notes')).toBeTruthy()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('says so when the list is empty or may be incomplete', async () => {
    renderApp({ listApps: { ...fixtures.apps, apps: [] } })
    expect(await screen.findByRole('heading', { name: 'No applications were found.' })).toBeTruthy()
    cleanup()
    renderApp({ listApps: { ...fixtures.apps, complete: false } })
    expect(await screen.findByText(t.apps.incomplete)).toBeTruthy()
  })

  it('searches name, publisher and identifier, filters by source, and clears the filters', async () => {
    const { container } = renderApp({ listApps: fixtures.apps })
    const search = await screen.findByRole('searchbox')
    fireEvent.change(search, { target: { value: 'ironbriar.shield' } })
    expect(bodyRows(container)).toHaveLength(1)
    expect(screen.getByText('1 of 3 applications')).toBeTruthy()
    fireEvent.change(search, { target: { value: 'labs' } })
    expect(bodyRows(container)[0]!.textContent).toContain('Lumavane Notes')
    fireEvent.change(search, { target: { value: 'nothing like this' } })
    expect(screen.getByRole('heading', { name: 'No application matches.' })).toBeTruthy()
    fireEvent.click(button('Clear filters'))
    expect(bodyRows(container)).toHaveLength(3)
    const source = screen.getByRole('combobox', { name: t.apps.sourceFilter })
    expect([...source.querySelectorAll('option')].map((o) => o.textContent)).toEqual([
      'All sources',
      'Application bundle',
      'Installer package',
      'Homebrew',
    ])
    fireEvent.change(source, { target: { value: 'homebrew' } })
    expect(bodyRows(container).map((row) => row.querySelector('.cell-title')!.textContent)).toEqual(['Fennick Terminal'])
    // Ctrl with F goes to the search field.
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true })
    expect(document.activeElement).toBe(search)
  })

  it('opens the detail with the keyboard, and says every blocker in a sentence', async () => {
    const { container, ipc } = renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table')
    const rows = bodyRows(container) as HTMLElement[]
    expect(rows.map((row) => row.tabIndex)).toEqual([0, -1, -1])
    rows[0]!.focus()
    fireEvent.keyDown(rows[0]!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(rows[1])
    fireEvent.keyDown(rows[1]!, { key: 'Enter' })
    expect(screen.getByRole('heading', { level: 2, name: 'Ironbriar Shield' })).toBeTruthy()
    expect(screen.getByText('com.example.ironbriar.shield')).toBeTruthy()
    expect(screen.getByText('All users')).toBeTruthy()
    expect(screen.getByText(t.blocker.sentence['security-product'])).toBeTruthy()
    expect(screen.getByText(t.blocker.sentence['needs-admin'])).toBeTruthy()
    expect(button('Uninstall...').disabled).toBe(true)
    expect(ipc.planUninstall).not.toHaveBeenCalled()
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(screen.queryByRole('heading', { level: 2 })).toBeNull()
  })

  async function startUninstall(outcome: RunOutcome | Promise<RunOutcome>) {
    const view = renderApp({ listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall }, (fake) =>
      fake.runPlan.mockReturnValue(Promise.resolve(outcome)),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(view.ipc.runPlan).toHaveBeenCalled())
    return view
  }

  it('sends the key of the application and then only the ID of the plan', async () => {
    const { ipc } = await startUninstall(fixtures.results.uninstallVerified)
    // The key, and the one choice of an uninstall, which is "no" unless the person ticked it.
    expect(ipc.planUninstall.mock.calls).toEqual([[fixtures.apps.apps[0]!.key, { removeSystemSettings: false }]])
    expect(ipc.runPlan.mock.calls).toEqual([[fixtures.plans.uninstall.id]])
  })

  it('asks nothing itself: while the native dialog is open it shows the plan number of the dialog', async () => {
    const run = pending<RunOutcome>()
    await startUninstall(run.promise)
    expect(await screen.findAllByText(t.job.confirming)).not.toHaveLength(0)
    expect(screen.getByText('Plan abababab')).toBeTruthy()
    expect(screen.queryByText(/are you sure/i)).toBeNull()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('says "Verified removed" for a verified removal and leads to the leftovers of that removal', async () => {
    const { ipc } = await startUninstall(fixtures.results.uninstallVerified)
    const heading = await screen.findByRole('heading', { name: 'Verified removed' })
    expect(document.activeElement).toBe(heading)
    expect(screen.getByText('SpiderCleaner read the list of applications again. Lumavane Notes is no longer in it.')).toBeTruthy()
    // After a job the list is read again.
    expect(ipc.listApps).toHaveBeenCalledTimes(2)
    ipc.listRemovals.mockResolvedValue(fixtures.removals)
    ipc.scanLeftovers.mockResolvedValue(fixtures.scan)
    fireEvent.click(button('Look for leftovers'))
    expect(await screen.findByRole('heading', { name: 'Leftovers of Lumavane Notes' })).toBeTruthy()
    expect(ipc.scanLeftovers.mock.calls).toEqual([['00000000000000000000000000000011']])
  })

  it('shows a failure message of 2000 characters and many lines in full, as one block that keeps its lines', async () => {
    // The longest text an adapter sends: its own sentences first, then what the program printed, cut at 2000.
    const first =
      'dpkg ended with an error. The package is still installed. dpkg keeps a note that its removal was asked for (shown as "ri" or "pi" by dpkg -l). The note removes nothing by itself.'
    const lines = [first]
    for (let i = 1; lines.join('\n').length < 2000; i += 1) {
      lines.push(`dpkg: warning: while removing lumavane-notes, directory '/opt/lumavane/plugins/${String(i).padStart(3, '0')}' not empty so not removed`)
    }
    const message = lines.join('\n').slice(0, 2000)
    expect(message).toHaveLength(2000)
    expect(message.split('\n').length).toBeGreaterThan(15)
    const failed = fixtures.results.uninstallFailed
    if (failed.status !== 'finished' || failed.result.kind !== 'uninstall') throw new Error('not an uninstall result')
    const { container } = await startUninstall({
      ...failed,
      result: { ...failed.result, native: { outcome: 'failed', exitCode: 1, message } },
    })
    expect(await screen.findByRole('heading', { name: 'Not removed' })).toBeTruthy()
    const said = container.querySelectorAll('.said .path')
    expect(said).toHaveLength(2)
    // Not shortened, not joined to one line, no line dropped: character for character what Rust sent.
    expect(said[1]!.textContent).toBe(message)
    expect(said[1]!.textContent!.endsWith(message.slice(-40))).toBe(true)
    expect(container.textContent).not.toContain('...')
    expect(said[1]!.closest('.result')).not.toBeNull()
    // The label, the button and the note below the text are still there.
    expect(screen.getByText(t.apps.result.uninstallerSaid)).toBeTruthy()
    expect(screen.getByText(t.apps.result.noLeftovers)).toBeTruthy()
    expect(button('Done')).toBeTruthy()
  })

  it('never says "verified removed" when the uninstaller failed, and offers no leftovers', async () => {
    const { container } = await startUninstall(fixtures.results.uninstallFailed)
    expect(await screen.findByRole('heading', { name: 'Not removed' })).toBeTruthy()
    expect(screen.getByText(t.apps.result.reason['native-failed'])).toBeTruthy()
    expect(screen.getByText('Exit code 1')).toBeTruthy()
    expect(screen.getByText('exit code 1')).toBeTruthy()
    expect(screen.getByText(t.apps.result.noLeftovers)).toBeTruthy()
    expect(container.textContent).not.toMatch(/verified removed/i)
    expect(container.querySelector('.tone-success')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Look for leftovers' })).toBeNull()
  })

  it('says why the uninstaller was not started when the application got blocked', async () => {
    await startUninstall(fixtures.results.uninstallBlocked)
    expect(await screen.findByRole('heading', { name: 'Not removed' })).toBeTruthy()
    expect(screen.getByText(t.blocker.sentence.running)).toBeTruthy()
    expect(screen.getByText(t.apps.result.blocked)).toBeTruthy()
  })

  it('changes nothing and says so when the person declines in the dialog', async () => {
    await startUninstall(fixtures.results.declined)
    expect(await screen.findByText(t.job.declined)).toBeTruthy()
    expect(screen.getByRole('heading', { level: 2, name: 'Lumavane Notes' })).toBeTruthy()
    await waitFor(() => expect(document.activeElement).toBe(button('Uninstall...')))
  })

  it('shows the sentence for the code when the plan is refused', async () => {
    renderApp({ listApps: fixtures.apps }, (fake) => fake.planUninstall.mockRejectedValue(errorCase('blocked')))
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    expect((await screen.findByRole('alert')).textContent).toBe(t.blocker.sentence.running)
  })
})

describe('Leftovers', () => {
  const answers = { listRemovals: fixtures.removals, scanLeftovers: fixtures.scan, planCleanup: fixtures.plans.cleanup }

  async function scanned(prepare?: Parameters<typeof renderApp>[1]) {
    const view = renderApp(answers, prepare)
    open('Leftovers')
    fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
    await screen.findByRole('heading', { name: 'Leftovers of Lumavane Notes' })
    return view
  }

  it('says what to do when nothing has been uninstalled', async () => {
    renderApp({ listRemovals: { removed: [] } })
    open('Leftovers')
    expect(await screen.findByText(t.leftovers.empty)).toBeTruthy()
  })

  it('lets only a removal of this session be chosen, and says why for the others', async () => {
    const { ipc } = renderApp(answers)
    open('Leftovers')
    const old = (await screen.findByRole('button', { name: /Brightmere Calendar/ })) as HTMLButtonElement
    expect(old.disabled).toBe(true)
    expect(screen.getByText(t.leftovers.cannotScan)).toBeTruthy()
    expect(screen.getByText(t.leftovers.choose)).toBeTruthy()
    expect(ipc.scanLeftovers).not.toHaveBeenCalled()
  })

  it('groups the candidates and starts with only the verified cache chosen', async () => {
    await scanned()
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
      'Verified: caches and logs',
      'Verified: settings and data',
      'Uncertain',
      'Protected',
    ])
    expect(screen.getByText(t.leftovers.appDataNote)).toBeTruthy()
    const boxes = screen.getAllByRole('checkbox') as HTMLInputElement[]
    // Two can be chosen at all. The window does not decide that: it reads `selectable` and `preselected`.
    expect(boxes.map((box) => [box.getAttribute('aria-label'), box.checked])).toEqual([
      ['Choose ~/Library/Caches/com.example.lumavane.notes', true],
      ['Choose ~/Library/Preferences/com.example.lumavane.notes.plist', false],
    ])
    expect(screen.getByText('1 chosen, 48 kB')).toBeTruthy()
  })

  it('says in visible text why a row cannot be chosen', async () => {
    await scanned()
    const row = (path: string) => screen.getByText(aPath(path)).closest('li')!
    expect(row('~/Library/Logs/com.example.lumavane.Notes').textContent).toContain(t.leftovers.why.supporting)
    expect(row('~/Library/Application Support/com.example.lumavane.notes').textContent).toContain(t.leftovers.contradiction['other-owner'])
    expect(row('~/Library/Application Support/com.example.lumavane.notes').textContent).toContain('Not measured')
    expect(row('~/Library/WebKit/com.example.lumavane.notes').textContent).toContain('It has hard links.')
    for (const path of ['~/Library/Logs/com.example.lumavane.Notes', '~/Library/WebKit/com.example.lumavane.notes']) {
      expect(row(path).querySelector('input')).toBeNull()
    }
  })

  it('moves what is chosen: the scan ID and the candidate IDs go out, one line per action comes back', async () => {
    const { ipc } = await scanned((fake) => fake.runPlan.mockResolvedValue(fixtures.results.cleanupPartial))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Choose ~/Library/Preferences/com.example.lumavane.notes.plist' }))
    expect(screen.getByText('2 chosen, 49.5 kB')).toBeTruthy()
    expect(screen.getByText(t.leftovers.moveNote)).toBeTruthy()
    fireEvent.click(button('Move to recovery folder...'))
    expect(await screen.findByRole('heading', { name: 'Partly moved' })).toBeTruthy()
    expect(ipc.planCleanup.mock.calls).toEqual([
      ['00000000000000000000000000000041', ['00000000000000000000000000000051', '00000000000000000000000000000052']],
    ])
    expect(ipc.runPlan.mock.calls).toEqual([[fixtures.plans.cleanup.id]])
    expect(screen.getByText('2 of 3 moved')).toBeTruthy()
    const lines = screen.getAllByRole('listitem').filter((li) => li.className === 'line').map((li) => li.textContent)
    expect(lines).toEqual([
      '~/Library/Caches/com.example.lumavane.notesDone',
      `~/Library/Preferences/com.example.lumavane.notes.plistSkipped${t.skip.stale}`,
      `~/Library/WebKit/com.example.lumavane.notesDone${t.action.needsAttention}`,
    ])
    ipc.listRecovery.mockResolvedValue(fixtures.recovery.journal)
    fireEvent.click(button('Open Recovery'))
    expect(await screen.findByRole('table', { name: 'Items in the recovery folder' })).toBeTruthy()
  })

  it('calls a move that was skipped what it is, with its reason, and offers no Recovery that got nothing', async () => {
    await scanned((fake) => fake.runPlan.mockResolvedValue(fixtures.results.cleanupSkipped))
    fireEvent.click(button('Move to recovery folder...'))
    const heading = await screen.findByRole('heading', { name: 'Nothing was moved' })
    // Not the look of a failure: nothing went wrong.
    expect(heading.closest('.result')!.querySelector('.tone-danger')).toBeNull()
    expect(screen.getByText('0 of 1 moved')).toBeTruthy()
    const lines = screen.getAllByRole('listitem').filter((li) => li.className === 'line').map((li) => li.textContent)
    expect(lines).toEqual([`~/Library/Caches/com.example.lumavane.notesSkipped${t.skip['in-use']}`])
    // Nothing of this job is in the recovery folder, so there is nothing to open there.
    expect(screen.queryByRole('button', { name: 'Open Recovery' })).toBeNull()
    expect(button('Done')).toBeTruthy()
  })

  it('disables the move with nothing chosen', async () => {
    await scanned()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Choose ~/Library/Caches/com.example.lumavane.notes' }))
    expect(screen.getByText('Nothing chosen')).toBeTruthy()
    expect(button('Move to recovery folder...').disabled).toBe(true)
  })

  it('looks again once by itself when the scan is gone on the Rust side', async () => {
    const { ipc } = await scanned((fake) => {
      fake.planCleanup.mockRejectedValueOnce(errorCase('unknown-scan'))
      fake.runPlan.mockResolvedValue(fixtures.results.cleanupPartial)
    })
    fireEvent.click(button('Move to recovery folder...'))
    expect(await screen.findByRole('heading', { name: 'Partly moved' })).toBeTruthy()
    expect(ipc.scanLeftovers).toHaveBeenCalledTimes(2)
    expect(ipc.planCleanup).toHaveBeenCalledTimes(2)
  })

  it('offers nothing when the application is installed again', async () => {
    renderApp(answers, (fake) => fake.scanLeftovers.mockRejectedValue(errorCase('not-removed')))
    open('Leftovers')
    fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
    expect(await screen.findByRole('heading', { name: t.leftovers.installedAgain })).toBeTruthy()
    expect(screen.queryByRole('checkbox')).toBeNull()
  })

  it('says so when a scan finds nothing', async () => {
    renderApp({ ...answers, scanLeftovers: { ...fixtures.scan, candidates: [] } })
    open('Leftovers')
    fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
    expect(await screen.findByText(t.leftovers.none)).toBeTruthy()
  })
})

describe('Recovery', () => {
  const answers = {
    listRecovery: fixtures.recovery.journal,
    planRestore: fixtures.plans.restore,
    planPurge: fixtures.plans.purge,
    planPurgeChanged: fixtures.plans.purgeChanged,
  }
  const cachePath = '~/Library/Caches/com.example.lumavane.notes'
  const prefsPath = '~/Library/Preferences/com.example.lumavane.notes.plist'
  const itemA = '00000000000000000000000000000031'

  async function listed(prepare?: Parameters<typeof renderApp>[1], extra = {}) {
    const view = renderApp({ ...answers, ...extra }, prepare)
    open('Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    return view
  }

  it('lists the items, what needs attention, and what it leaves alone', async () => {
    // Rust keeps the report of the state in step with the list: one item needs a person.
    const state = structuredClone(fixtures.state.sample)
    if (state.engine.mode === 'sample') state.engine.report.needsAttention = [fixtures.recovery.journal.items[1]!.item]
    const { container } = await listed(undefined, { appState: state })
    expect(screen.getByText('2 items, 49.5 kB. Space is freed only when an item is deleted for good.')).toBeTruthy()
    const rows = bodyRows(container)
    expect(rows).toHaveLength(2)
    expect(rows[0]!.textContent).toContain('Lumavane Notes')
    expect(rows[0]!.textContent).toContain('Cache')
    // No name on record: the identifier stands in.
    expect(rows[1]!.querySelector('.col-app')!.textContent).toBe('com.example.lumavane.notes')
    expect(rows[1]!.querySelector('.col-state')!.textContent).toBe('Needs attention')
    expect(rows[0]!.querySelector('.col-state')!.textContent).toBe('')
    expect(screen.getByText(t.recovery.orphans(1))).toBeTruthy()
    expect(screen.getByText('not-an-item')).toBeTruthy()
    expect(await screen.findByRole('button', { name: /Recovery, 1 item needs attention/ })).toBeTruthy()
    // The two columns without a visible title have one for a screen reader.
    expect(container.querySelector('thead th.col-check')!.textContent).toBe('Choose')
  })

  it('says that the recovery folder is empty', async () => {
    renderApp({ listRecovery: { ...fixtures.recovery.journal, items: [], orphans: [] } })
    open('Recovery')
    expect(await screen.findByText('The recovery folder is empty.')).toBeTruthy()
  })

  it('enables the buttons by what is chosen', async () => {
    await listed()
    expect(button('Restore...').disabled).toBe(true)
    expect(button('Delete for good...').disabled).toBe(true)
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
    expect(screen.getByText('1 chosen')).toBeTruthy()
    expect(button('Restore...').disabled).toBe(false)
    expect(button('Delete for good...').disabled).toBe(false)
    // With an item that needs attention too, only a restore is offered.
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${prefsPath}` }))
    expect(button('Restore...').disabled).toBe(false)
    expect(button('Delete for good...').disabled).toBe(true)
    expect(screen.getByText(t.recovery.attentionNote)).toBeTruthy()
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
    expect(button('Delete changed content...').disabled).toBe(false)
    expect(screen.queryByRole('button', { name: 'Delete for good...' })).toBeNull()
  })

  it('toggles a row with Space and moves between rows with the arrow keys', async () => {
    const { container } = await listed()
    const rows = bodyRows(container) as HTMLElement[]
    rows[0]!.focus()
    fireEvent.keyDown(rows[0]!, { key: ' ' })
    expect((screen.getByRole('checkbox', { name: `Choose ${cachePath}` }) as HTMLInputElement).checked).toBe(true)
    fireEvent.keyDown(rows[0]!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(rows[1])
  })

  it('restores: a put back item whose content changed is a success with a warning note', async () => {
    const { ipc } = await listed((fake) => fake.runPlan.mockResolvedValue(fixtures.results.restoreChanged))
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
    fireEvent.click(button('Restore...'))
    expect(await screen.findByRole('heading', { name: 'Put back' })).toBeTruthy()
    expect(ipc.planRestore.mock.calls).toEqual([[[itemA]]])
    expect(screen.getByText('1 of 1 put back')).toBeTruthy()
    const line = screen.getByText(aPath(cachePath)).closest('li')!
    expect(line.textContent).toContain(t.action.changedInRecovery)
    expect(line.querySelector('.tone-warning')).toBeTruthy()
    fireEvent.click(button('Done'))
    await screen.findByRole('table')
    expect(ipc.listRecovery.mock.calls.length).toBeGreaterThanOrEqual(2)
  })

  it('does not delete changed content by itself: it offers a review, which shows both sides', async () => {
    const second = pending<RunOutcome>()
    const { ipc } = await listed((fake) =>
      fake.runPlan.mockResolvedValueOnce(fixtures.results.purgeSkipped).mockReturnValueOnce(second.promise),
    )
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
    fireEvent.click(button('Delete for good...'))
    expect(await screen.findByRole('heading', { name: 'Nothing was deleted' })).toBeTruthy()
    expect(ipc.planPurge.mock.calls).toEqual([[[itemA]]])
    // The result names no path, so the line takes it from the plan.
    expect(screen.getByText(aPath(cachePath)).closest('li')!.textContent).toContain(t.action.purgeStale)
    fireEvent.click(button('Review changed content...'))
    await waitFor(() => expect(ipc.planPurgeChanged.mock.calls).toEqual([[[itemA]]]))
    expect(await screen.findByText(t.job.confirming)).toBeTruthy()
    expect(screen.getAllByText('Moved in')).toHaveLength(2)
    expect(screen.getByText('Folder, 48.5 kB, 13 entries')).toBeTruthy()
    expect(screen.getByText('Nothing is there now')).toBeTruthy()
    expect(screen.getByText('Plan abababab')).toBeTruthy()
  })

  it('says that the content is as it was when the review is refused with not-changed', async () => {
    await listed(
      (fake) => fake.planPurgeChanged.mockRejectedValue(errorCase('not-changed')),
      { listRecovery: { ...fixtures.recovery.journal, items: [fixtures.recovery.journal.items[1]!] } },
    )
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${prefsPath}` }))
    fireEvent.click(button('Delete changed content...'))
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode['not-changed'])
  })

  it('shows the list from the item folders read-only while the journal is damaged', async () => {
    renderApp({ appState: fixtures.state.journalDamaged, listRecovery: fixtures.recovery.manifests })
    open('Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(screen.getByText(t.recovery.manifests)).toBeTruthy()
    expect(screen.getByText(t.recovery.unreadable(1))).toBeTruthy()
    expect(screen.queryByRole('checkbox')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Restore...' })).toBeNull()
    expect(screen.getByText('00000000000000000000000000000033')).toBeTruthy()
  })
})

describe('History', () => {
  it('lists the jobs, and only "Completed" looks like a success', async () => {
    const { container } = renderApp({ listHistory: fixtures.history })
    open('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    const rows = bodyRows(container)
    expect(rows.map((row) => [row.children[2]!.textContent, row.children[3]!.textContent, row.children[4]!.textContent])).toEqual([
      ['Check after an unfinished job', 'Several or none', 'Running'],
      ['Move to recovery folder', 'Lumavane Notes', 'Partly done'],
      ['Uninstall', 'Lumavane Notes', 'Completed'],
    ])
    expect(rows.map((row) => Boolean(row.querySelector('.tone-success')))).toEqual([false, false, true])
  })

  it('asks for 200 jobs and opens the steps of a job with the reason as a sentence', async () => {
    const { ipc } = renderApp({ listHistory: fixtures.history })
    open('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    expect(ipc.listHistory.mock.calls).toEqual([[200]])
    const toggles = screen.getAllByRole('button', { name: /Show the steps of/ })
    expect(toggles[1]!.getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(toggles[1]!)
    expect(toggles[1]!.getAttribute('aria-expanded')).toBe('true')
    const steps = screen.getByRole('table', { name: 'Steps of the job' })
    // Each step says which item it was.
    expect([...steps.querySelectorAll(':scope > tbody > tr')].map((row) => row.textContent)).toEqual([
      '1Move to recovery folder~/Library/Caches/com.example.lumavane.notesDone',
      `2Move to recovery folder~/Library/Preferences/com.example.lumavane.notes.plistSkipped${t.skip.stale}`,
    ])
    expect(steps.querySelector('thead')!.textContent).toBe('StepActionItemResultReason')
    expect(screen.getByRole('table', { name: 'What SpiderCleaner did' }).querySelector('thead th.col-expand')!.textContent).toBe('Steps')
    fireEvent.click(toggles[0]!)
    expect(screen.getByText(t.history.noActions)).toBeTruthy()
  })

  it('calls a job whose steps were all skipped "Skipped", not "Failed", and gives the reason with the step', async () => {
    const history = structuredClone(fixtures.history)
    const job = history.jobs[1]!
    job.outcome = 'skipped'
    job.actions = [{ ...job.actions[1]!, index: 0, result: 'skipped', reason: 'in-use' }]
    const { container } = renderApp({ listHistory: history })
    open('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    const row = bodyRows(container)[1]!
    expect(row.children[4]!.textContent).toBe('Skipped')
    expect(row.querySelector('.tone-danger')).toBeNull()
    expect(row.querySelector('.tone-warning')).toBeTruthy()
    fireEvent.click(screen.getAllByRole('button', { name: /Show the steps of/ })[1]!)
    const steps = screen.getByRole('table', { name: 'Steps of the job' })
    expect(steps.querySelector(':scope > tbody > tr')!.textContent).toBe(
      `1Move to recovery folder~/Library/Preferences/com.example.lumavane.notes.plistSkipped${t.skip['in-use']}`,
    )
  })

  it('shows a stored reason it has no sentence for as it is', async () => {
    const history = structuredClone(fixtures.history)
    history.jobs[1]!.actions[1]!.reason = 'exit code 3'
    renderApp({ listHistory: history })
    open('History')
    fireEvent.click((await screen.findAllByRole('button', { name: /Show the steps of/ }))[1]!)
    expect(screen.getByText('exit code 3')).toBeTruthy()
  })

  it('says so when nothing has been done', async () => {
    renderApp({ listHistory: { jobs: [] } })
    open('History')
    expect(await screen.findByText('Nothing has been done yet.')).toBeTruthy()
  })
})

describe('Settings', () => {
  it('has appearance, automatic updates, the sample group and About as the last row', async () => {
    const { container } = renderApp()
    open('Settings')
    const group = await screen.findByRole('radiogroup', { name: 'Appearance' })
    expect(within(group).getAllByRole('radio').map((radio) => [(radio as HTMLInputElement).value, (radio as HTMLInputElement).checked])).toEqual([
      ['system', true],
      ['light', false],
      ['dark', false],
    ])
    expect((screen.getByRole('switch', { name: 'Automatic updates' }) as HTMLInputElement).checked).toBe(true)
    expect(screen.getByText('/Users/example/Library/Application Support/io.spidercleaner.desktop.dev/sandbox')).toBeTruthy()
    const cards = [...container.querySelectorAll('.group-card')]
    expect(cards.at(-1)!.textContent).toBe('About SpiderCleaner')
    expect(cards.at(-1)!.querySelectorAll('button')).toHaveLength(1)
    // No account card: the app has no account.
    expect(container.textContent).not.toMatch(/account|log out/i)
  })

  it('stores a change and shows what came back', async () => {
    const { ipc } = renderApp({ setSettings: fixtures.settings.changed })
    open('Settings')
    fireEvent.click(await screen.findByRole('radio', { name: 'Dark' }))
    await waitFor(() => expect((screen.getByRole('radio', { name: 'Dark' }) as HTMLInputElement).checked).toBe(true))
    expect(ipc.setSettings.mock.calls).toEqual([[{ appearance: 'dark' }]])
    expect(document.documentElement.dataset.theme).toBe('dark')
    fireEvent.click(screen.getByRole('switch', { name: 'Automatic updates' }))
    await waitFor(() => expect(ipc.setSettings.mock.calls[1]).toEqual([{ automaticUpdates: true }]))
  })

  it('says that updates are off in a development build, and nothing that this build does not do', async () => {
    const { container } = renderApp({ aboutInfo: fixtures.about })
    open('Settings')
    // Said once, as what the switch means here. The switch stays and is stored.
    const detail = await screen.findByText('Updates are off in a development build.')
    const toggle = screen.getByRole('switch', { name: 'Automatic updates' }) as HTMLInputElement
    expect(toggle.getAttribute('aria-describedby')).toBe(detail.id)
    expect(screen.getAllByText('Updates are off in a development build.')).toHaveLength(1)
    // It checks nothing, so it does not say that it checks once a day.
    expect(container.textContent).not.toContain('checks once a day')
    expect(screen.queryByText(t.settings.automaticUpdatesOn)).toBeNull()
    expect(screen.queryByText(t.settings.automaticUpdatesOff)).toBeNull()
    expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Restart to update' })).toBeNull()
    // This build lists no link (the switch in about.rs off), so no row leads to the release page.
    expect(screen.queryByRole('button', { name: /All releases/ })).toBeNull()
  })

  it('links a build that cannot update itself to the release page, once there is one', async () => {
    const { ipc } = renderApp({ aboutInfo: fixtures.aboutWithLinks, openLink: null })
    open('Settings')
    const row = await screen.findByRole('button', { name: 'All releases, opens in the browser' })
    fireEvent.click(row)
    // The window names the link. Rust holds the address.
    await waitFor(() => expect(ipc.openLink.mock.calls).toEqual([['releases']]))
  })

  it('says what the switch means in a build that updates itself', async () => {
    const { ipc } = renderApp({
      appState: fixtures.state.unavailableRelease,
      updateState: fixtures.updates[1]!,
      setSettings: { ...fixtures.settings.defaults, automaticUpdates: false },
    })
    open('Settings')
    expect(await screen.findByText(t.settings.automaticUpdatesOn)).toBeTruthy()
    fireEvent.click(screen.getByRole('switch', { name: 'Automatic updates' }))
    expect(await screen.findByText(t.settings.automaticUpdatesOff)).toBeTruthy()
    expect(ipc.setSettings.mock.calls).toEqual([[{ automaticUpdates: false }]])
    // A released build has its updater: no link to the release page instead of it.
    expect(ipc.aboutInfo).not.toHaveBeenCalled()
  })

  it('shows every state of the updater with its own text and action', async () => {
    const expected: [string, string | null][] = [
      ['Not checked yet', 'Check now'],
      [/^Last checked /.source, 'Check now'],
      ['Checking', null],
      [/^Up to date\. Checked /.source, 'Check now'],
      ['Version 0.2.0 is available', 'Download'],
      ['Downloading version 0.2.0', null],
      ['Downloading version 0.2.0, 1 MB of 8.3 MB', null],
      ['Version 0.2.0 is ready', 'Restart to update'],
      ['Could not download the update.', 'Check now'],
    ]
    const states = fixtures.updates.slice(1)
    expect(states).toHaveLength(expected.length)
    const { events } = renderApp({ appState: fixtures.state.unavailableRelease, updateState: states[0]! })
    open('Settings')
    await screen.findByText('Check for updates')
    for (const [i, state] of states.entries()) {
      act(() => events.emit.updateState(state))
      const row = screen.getByText('Check for updates').closest('.setting') as HTMLElement
      expect(within(row).getByRole('status').textContent).toMatch(new RegExp(expected[i]![0]))
      const buttons = within(row).queryAllByRole('button').map((b) => b.textContent)
      expect(buttons, state.state).toEqual(expected[i]![1] ? [expected[i]![1]] : [])
    }
  })

  it('calls the updater only when asked, and shows what the events say', async () => {
    const checking = fixtures.updates.find((update) => update.state === 'checking')!
    const { ipc, events } = renderApp({
      appState: fixtures.state.unavailableRelease,
      updateState: fixtures.updates[1]!,
      // As Rust answers: at once, with the state the call left behind.
      updateCheck: checking,
      updateDownload: fixtures.updates[6]!,
    })
    open('Settings')
    fireEvent.click(await screen.findByRole('button', { name: 'Check now' }))
    await waitFor(() => expect(ipc.updateCheck).toHaveBeenCalledTimes(1))
    act(() => events.emit.updateState(checking))
    act(() => events.emit.updateState(fixtures.updates[5]!))
    fireEvent.click(await screen.findByRole('button', { name: 'Download' }))
    await waitFor(() => expect(ipc.updateDownload).toHaveBeenCalledTimes(1))
    act(() => events.emit.updateState(fixtures.updates[7]!))
    expect(await screen.findByText('Downloading version 0.2.0, 1 MB of 8.3 MB')).toBeTruthy()
    expect(ipc.updateCheck).toHaveBeenCalledTimes(1)
    expect(ipc.updateDownload).toHaveBeenCalledTimes(1)
    expect(ipc.updateRestart).not.toHaveBeenCalled()
  })

  it('resets the sample data and plays a restart only on request', async () => {
    const { ipc } = renderApp({ resetSampleData: fixtures.state.confirmedDeclined, samplePlayRestart: 1 })
    open('Settings')
    fireEvent.click(await screen.findByRole('button', { name: 'Reset...' }))
    expect(await screen.findByText(t.settings.resetDeclined)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Play restart' }))
    expect(await screen.findByText('The restart was played. 1 application was removed.')).toBeTruthy()
    expect(ipc.resetSampleData).toHaveBeenCalledTimes(1)
  })
})

describe('About', () => {
  async function opened(about = fixtures.about) {
    const view = renderApp({ aboutInfo: about, aboutDocument: fixtures.document, openLink: null })
    open('Settings')
    fireEvent.click(await screen.findByRole('button', { name: 'About SpiderCleaner' }))
    await screen.findByText('Developed by Fahed Alhammadi')
    return view
  }

  it('shows the brand panel with the version the app reports, and only the footer below the rows', async () => {
    const { container } = await opened({ ...fixtures.about, version: '9.8.7' })
    expect(screen.getByRole('heading', { level: 1, name: 'About SpiderCleaner' })).toBeTruthy()
    const panel = container.querySelector('.brand-panel')!
    expect(panel.textContent).toBe('SpiderCleanerVersion 9.8.7Developed by Fahed Alhammadi')
    // No tagline is approved, so there is none.
    expect(container.querySelector('.brand-tagline')).toBeNull()
    expect(container.querySelector('.about-footer')!.textContent).toBe('\u00a9 2026 Fahed Alhammadi')
    expect(container.querySelector('.page-main')!.lastElementChild!.className).toBe('about-footer')
    expect(container.textContent).not.toMatch(/All rights reserved|https?:|github/i)
  })

  it('hides every row without a destination, and a heading without rows', async () => {
    await opened()
    const rows = screen.getAllByRole('button').filter((b) => b.classList.contains('setting-link'))
    expect(rows.map((row) => row.textContent)).toEqual(['What\u2019s new', 'Software licenseMIT', 'Third-party licenses'])
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual(['Project', 'Legal'])
  })

  it('shows all rows in the approved order once the links exist, and passes only the name of a link', async () => {
    const { ipc, container } = await opened(fixtures.aboutWithLinks)
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual(['Support', 'Project', 'Legal'])
    const rows = [...container.querySelectorAll('.setting-link .setting-title')].map((row) => row.firstChild!.textContent)
    expect(rows).toEqual([
      'Help and documentation',
      'Send feedback',
      'Official website',
      'Source code',
      'What\u2019s new',
      'Privacy policy',
      'Software license',
      'Third-party licenses',
    ])
    fireEvent.click(screen.getByRole('button', { name: 'Help and documentation, opens in the browser' }))
    expect(ipc.openLink.mock.calls).toEqual([['help']])
  })

  it('copies the version and says so', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true })
    await opened()
    fireEvent.click(screen.getByRole('button', { name: 'Version 0.1.0. Copy the version number' }))
    expect(await screen.findByText('Version copied')).toBeTruthy()
    expect(writeText).toHaveBeenCalledWith('0.1.0')
  })

  it('shows a bundled text as plain text, and Escape leads back step by step', async () => {
    const { ipc } = await opened()
    fireEvent.click(screen.getByRole('button', { name: /Software license/ }))
    expect(await screen.findByRole('heading', { level: 1, name: 'Software license' })).toBeTruthy()
    expect(ipc.aboutDocument.mock.calls).toEqual([['license']])
    const text = await screen.findByText(/MIT License/)
    expect(text.tagName).toBe('PRE')
    expect(text.children).toHaveLength(0)
    // A license keeps its own lines: the block is not wrapped a second time, it scrolls sideways.
    expect(text.classList.contains('fixed-lines')).toBe(true)
    expect(text.closest('.page-main')!.classList.contains('fixed-lines')).toBe(true)
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(await screen.findByText('Developed by Fahed Alhammadi')).toBeTruthy()
    // "What's new" is running text: it wraps to the block.
    fireEvent.click(screen.getByRole('button', { name: /What\u2019s new/ }))
    await screen.findByRole('heading', { level: 1, name: 'What\u2019s new' })
    await waitFor(() => expect(document.querySelector('pre.document-text')).toBeTruthy())
    expect(document.querySelector('pre.document-text')!.classList.contains('fixed-lines')).toBe(false)
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(await screen.findByText('Developed by Fahed Alhammadi')).toBeTruthy()
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeTruthy()
  })
})

describe('a path', () => {
  const namesOf = (path: string) => {
    const { container } = render(<PathText>{path}</PathText>)
    expect(container.textContent).toBe(path)
    return [...container.querySelectorAll('.path-name')].map((name) => name.textContent)
  }

  it('breaks after a separator, also the one of Windows, before it breaks inside a name', () => {
    // Each name is an element that stays on one line when it fits, so a line ends at a separator.
    expect(namesOf('~/Library/Application Support/com.example.notes')).toEqual([
      '~/',
      'Library/',
      'Application Support/',
      'com.example.notes',
    ])
    // Seen on Windows: the whole path was one name and broke as "Exampl / e Notes".
    expect(namesOf('~\\AppData\\Local\\Programs\\Example Notes')).toEqual(['~\\', 'AppData\\', 'Local\\', 'Programs\\', 'Example Notes'])
    expect(namesOf('C:\\Program Files\\Example Notes')).toEqual(['C:\\', 'Program Files\\', 'Example Notes'])
    expect(namesOf('com.example.notes')).toEqual(['com.example.notes'])
  })

  it('lets one long name break after a dot', () => {
    const { container } = render(<PathText>com.example.notes</PathText>)
    expect(container.querySelectorAll('wbr')).toHaveLength(2)
  })
})
