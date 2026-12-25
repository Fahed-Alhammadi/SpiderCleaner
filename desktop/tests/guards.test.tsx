/**
 * What must hold whatever the timing and whatever state the app is in: buttons that plan or run are off when
 * Rust would refuse, one writer per value, and no result is lost. Rust refuses most of this again on its side.
 * These tests hold the window's own part.
 */
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MAX_PURGE_ITEMS, type AppState, type RecoveryView, type RunOutcome, type UpdateState } from '../src/ipc'
import { t } from '../src/text'
import { fixtures } from './fixtures'
import { errorCase, pending, renderApp } from './helpers'

afterEach(cleanup)

const open = (label: string | RegExp) => fireEvent.click(screen.getByRole('button', { name: label }))
const button = (name: string | RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement
const cachePath = '~/Library/Caches/com.example.lumavane.notes'
const ready = fixtures.updates.find((update) => update.state === 'ready')!
const lists = {
  listApps: fixtures.apps,
  listRemovals: fixtures.removals,
  scanLeftovers: fixtures.scan,
  listRecovery: fixtures.recovery.journal,
}
const sample = (change: (engine: Extract<AppState['engine'], { mode: 'sample' }>) => void, from = fixtures.state.sample): AppState => {
  const state = structuredClone(from)
  if (state.engine.mode === 'sample') change(state.engine)
  return state
}

describe('what plans or runs is off when it would be refused', () => {
  const cases: [string, AppState, string][] = [
    ['a job runs', fixtures.state.running, t.disabled.jobRunning],
    ['the journal is damaged', fixtures.state.journalDamaged, t.disabled.journalDamaged],
    ['the window only reads', fixtures.state.readOnly, t.disabled.readOnly],
  ]
  for (const [when, state, reason] of cases) {
    it(`on every screen while ${when}, with the reason as text`, async () => {
      const { ipc } = renderApp({ ...lists, appState: state })
      // Applications: the detail of an application that could be uninstalled.
      fireEvent.click(await screen.findByText('Lumavane Notes'))
      expect(button('Uninstall...').disabled).toBe(true)
      expect(screen.getByText(reason)).toBeTruthy()

      // Leftovers: a scan with a chosen cache.
      open('Leftovers')
      fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
      expect(((await screen.findByRole('button', { name: 'Move to recovery folder...' })) as HTMLButtonElement).disabled).toBe(true)
      expect(screen.getByText(reason)).toBeTruthy()

      // Recovery: an item is chosen.
      open(/^Recovery/)
      await screen.findByRole('table', { name: 'Items in the recovery folder' })
      fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
      expect(button('Restore...').disabled).toBe(true)
      expect(button('Delete for good...').disabled).toBe(true)
      expect(screen.getByText(reason)).toBeTruthy()

      for (const call of [ipc.planUninstall, ipc.planCleanup, ipc.planRestore, ipc.planPurge, ipc.runPlan]) {
        expect(call).not.toHaveBeenCalled()
      }
    })
  }

  it('offers no checkbox for an item whose move is not finished', async () => {
    const list: RecoveryView = structuredClone(fixtures.recovery.journal)
    list.items[0]!.state = 'moved'
    list.items[1]!.state = 'purge-intended'
    renderApp({ listRecovery: list })
    open('Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(screen.queryAllByRole('checkbox', { name: /^Choose ~/ })).toHaveLength(0)
    expect(screen.getAllByText('Unfinished')).toHaveLength(2)
    // Nothing can be chosen, so "choose all" is off and no button does anything.
    expect((screen.getByRole('checkbox', { name: t.recovery.selectAll }) as HTMLInputElement).disabled).toBe(true)
    expect(button('Restore...').disabled).toBe(true)
    // Space on the row does not choose it either.
    const row = document.querySelector('tbody tr') as HTMLElement
    fireEvent.keyDown(row, { key: ' ' })
    expect(screen.getByText('Nothing chosen')).toBeTruthy()
  })

  it('keeps "Restart to update" off in the sidebar and in Settings while a job runs', async () => {
    const { ipc } = renderApp({ appState: fixtures.state.running, listApps: fixtures.apps, updateState: ready })
    await screen.findByText('Lumavane Notes')
    const inSidebar = within(screen.getByRole('navigation', { name: 'Main' })).getByRole('button', { name: 'Restart to update' })
    expect((inSidebar as HTMLButtonElement).disabled).toBe(true)
    open('Settings')
    await screen.findByText('Check for updates')
    for (const restart of screen.getAllByRole('button', { name: 'Restart to update' })) {
      expect((restart as HTMLButtonElement).disabled).toBe(true)
      fireEvent.click(restart)
    }
    expect(ipc.updateRestart).not.toHaveBeenCalled()
  })

  it('keeps "Reset..." and "Play restart" off while the window only reads or a job runs', async () => {
    for (const [state, reason] of [
      [fixtures.state.readOnly, t.disabled.readOnly],
      [fixtures.state.running, t.disabled.jobRunning],
    ] as const) {
      const { ipc } = renderApp({ appState: state })
      open('Settings')
      expect((await screen.findByRole('button', { name: 'Reset...' }) as HTMLButtonElement).disabled).toBe(true)
      expect(button('Play restart').disabled).toBe(true)
      expect(screen.getByText(reason)).toBeTruthy()
      expect(ipc.resetSampleData).not.toHaveBeenCalled()
      cleanup()
    }
  })

  it('keeps "Start a new journal..." off while the window only reads or a job runs', async () => {
    const damagedAndReadOnly = sample((engine) => void (engine.readOnly = true), fixtures.state.journalDamaged)
    const damagedAndBusy: AppState = { ...fixtures.state.journalDamaged, job: fixtures.state.running.job }
    for (const state of [damagedAndReadOnly, damagedAndBusy]) {
      const { ipc } = renderApp({ appState: state, listApps: fixtures.apps })
      const start = (await screen.findByRole('button', { name: 'Start a new journal...' })) as HTMLButtonElement
      expect(start.disabled).toBe(true)
      fireEvent.click(start)
      expect(ipc.rebuildJournal).not.toHaveBeenCalled()
      cleanup()
    }
    // Alone, the damaged journal leaves the button on: it is the way out.
    renderApp({ appState: fixtures.state.journalDamaged, listApps: fixtures.apps })
    expect(((await screen.findByRole('button', { name: 'Start a new journal...' })) as HTMLButtonElement).disabled).toBe(false)
  })

  it('offers the review of changed content only for an item that was skipped because it changed', async () => {
    const skipped = (code: 'stale' | 'missing'): RunOutcome => {
      const outcome = structuredClone(fixtures.results.purgeSkipped)
      if (outcome.status === 'finished' && outcome.result.kind === 'purge') {
        outcome.result.actions[0]!.reason = { kind: 'skip', code }
      }
      return outcome
    }
    for (const [code, offered] of [
      ['stale', true],
      ['missing', false],
    ] as const) {
      renderApp({ listRecovery: fixtures.recovery.journal, planPurge: fixtures.plans.purge, runPlan: skipped(code) })
      open('Recovery')
      await screen.findByRole('table', { name: 'Items in the recovery folder' })
      fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
      fireEvent.click(button('Delete for good...'))
      await screen.findByRole('heading', { name: 'Nothing was deleted' })
      expect(screen.queryAllByRole('button', { name: 'Review changed content...' })).toHaveLength(offered ? 1 : 0)
      cleanup()
    }
  })

  it('lets no more items be deleted at once than the confirmation names', async () => {
    const one = fixtures.recovery.journal.items[0]!
    const many: RecoveryView = {
      ...fixtures.recovery.journal,
      items: Array.from({ length: MAX_PURGE_ITEMS + 1 }, (_, n) => ({
        ...one,
        item: (0x100 + n).toString(16).padStart(32, '0'),
        displayPath: `~/Library/Caches/com.example.app${n}`,
      })),
    }
    const { ipc } = renderApp({ listRecovery: many, planRestore: fixtures.plans.restore })
    open('Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    fireEvent.click(screen.getByRole('checkbox', { name: t.recovery.selectAll }))
    expect(screen.getByText(`${MAX_PURGE_ITEMS + 1} chosen`)).toBeTruthy()
    // One too many: no delete, and the text says why. A restore names what it leaves out, so it stays on.
    const purge = button('Delete for good...')
    expect(purge.disabled).toBe(true)
    const note = screen.getByText(t.recovery.tooManyToDelete(MAX_PURGE_ITEMS))
    expect(purge.getAttribute('aria-describedby')).toBe(note.id)
    expect(button('Restore...').disabled).toBe(false)
    fireEvent.click(purge)
    expect(ipc.planPurge).not.toHaveBeenCalled()
    // One fewer and it is on again.
    fireEvent.click(screen.getByRole('checkbox', { name: 'Choose ~/Library/Caches/com.example.app0' }))
    expect(button('Delete for good...').disabled).toBe(false)
    expect(screen.queryByText(t.recovery.tooManyToDelete(MAX_PURGE_ITEMS))).toBeNull()
  })

  it('says what Rust said when a delete is refused as too long', async () => {
    renderApp({ listRecovery: fixtures.recovery.journal }, (fake) => fake.planPurge.mockRejectedValue(errorCase('too-many-items')))
    open('Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${cachePath}` }))
    fireEvent.click(button('Delete for good...'))
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode['too-many-items'])
    expect(Number(errorCase('too-many-items').detail)).toBe(MAX_PURGE_ITEMS)
  })
})

describe('one writer for each value', () => {
  const attention = (items: string[]) => sample((engine) => void (engine.report.needsAttention = items))
  const badge = () => screen.queryByRole('button', { name: /Recovery, \d+ items? needs? attention/ })

  it('counts what needs attention from the state alone, also after a job and whatever a list says', async () => {
    const item = fixtures.recovery.journal.items[1]!.item
    // The list on the screen is empty and Rust says one item needs a person: the state decides.
    const { events } = renderApp({ listApps: fixtures.apps, listRecovery: { ...fixtures.recovery.journal, items: [], orphans: [] } })
    await screen.findByText('Lumavane Notes')
    expect(badge()).toBeNull()
    act(() => events.emit.appState(attention([item])))
    expect(badge()!.textContent).toContain('1 item needs attention')

    // Reading a list changes nothing about it.
    open(/^Recovery/)
    await screen.findByText('The recovery folder is empty.')
    expect(badge()).toBeTruthy()

    // The event after a job carries the list as it is then. Here the item was dealt with.
    act(() => events.emit.appState(attention([])))
    expect(badge()).toBeNull()
  })

  it('keeps the badge while the row says "Needs attention", whatever events come', async () => {
    const item = fixtures.recovery.journal.items[1]!.item
    const { events } = renderApp({ appState: attention([item]), listRecovery: fixtures.recovery.journal })
    open(/^Recovery/)
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(await screen.findByRole('button', { name: /Recovery, 1 item needs attention/ })).toBeTruthy()
    // A job starts and ends somewhere: every state names the item, and the badge stays.
    act(() => events.emit.appState({ ...attention([item]), job: fixtures.state.running.job }))
    act(() => events.emit.appState(attention([item])))
    expect(badge()).toBeTruthy()
    expect(screen.getByText('Needs attention')).toBeTruthy()
  })

  it('shows the updater as the events report it, not as a late answer of the call', async () => {
    const checking = fixtures.updates.find((update) => update.state === 'checking')!
    const failed = fixtures.updates.find((update) => update.state === 'failed')!
    const answer = pending<UpdateState>()
    const { ipc, events } = renderApp(
      { appState: fixtures.state.unavailableRelease, updateState: fixtures.updates[1]! },
      (fake) => fake.updateCheck.mockReturnValue(answer.promise),
    )
    open('Settings')
    fireEvent.click(await screen.findByRole('button', { name: 'Check now' }))
    await waitFor(() => expect(ipc.updateCheck).toHaveBeenCalledTimes(1))
    // The check fails at once: both events are there before the call has answered.
    act(() => events.emit.updateState(checking))
    act(() => events.emit.updateState(failed))
    // Then the answer arrives, with the state the call left behind.
    await act(async () => {
      answer.resolve(checking)
      await answer.promise
    })
    const row = screen.getByText('Check for updates').closest('.setting') as HTMLElement
    expect(within(row).getByRole('status').textContent).toBe(t.settings.update.failed.download)
    // The button is still there: the person can try again.
    expect(within(row).getByRole('button', { name: 'Check now' })).toBeTruthy()
  })

  it('reads the state once more when a run has ended, and drops the answer if an event overtook it', async () => {
    const late = pending<AppState>()
    const { ipc, events } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, runPlan: fixtures.results.uninstallVerified },
      (fake) => fake.appState.mockResolvedValueOnce(fixtures.state.sample).mockReturnValueOnce(late.promise),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await screen.findByRole('heading', { name: 'Verified removed' })
    await waitFor(() => expect(ipc.appState).toHaveBeenCalledTimes(2))
    // Meanwhile another job has started, and the window heard of it.
    act(() => events.emit.appState(fixtures.state.running))
    // The answer says "no job". It is older than the event and must not take the job strip away.
    await act(async () => {
      late.resolve(fixtures.state.sample)
      await late.promise
    })
    expect(screen.getByText('1 of 3')).toBeTruthy()
  })

  it('takes a job that never ended on the screen out of the way with that same read', async () => {
    // The event that says "no job" was lost or came first. The read after the run puts it right.
    const { ipc, events } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall },
      (fake) => fake.appState.mockResolvedValue(fixtures.state.sample),
    )
    const run = pending<RunOutcome>()
    ipc.runPlan.mockReturnValue(run.promise)
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(ipc.runPlan).toHaveBeenCalled())
    act(() => events.emit.appState(fixtures.state.starting))
    expect(await screen.findByText('Uninstall: Preparing')).toBeTruthy()
    await act(async () => {
      run.resolve(fixtures.results.uninstallVerified)
      await run.promise
    })
    await waitFor(() => expect(screen.queryByText('Uninstall: Preparing')).toBeNull())
    expect(screen.getByRole('heading', { name: 'Verified removed' })).toBeTruthy()
  })
})

describe('nothing is lost and nothing fails without a word', () => {
  it('shows how a job ended when the person had gone to another screen', async () => {
    const run = pending<RunOutcome>()
    const { ipc } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, listHistory: fixtures.history },
      (fake) => fake.runPlan.mockReturnValue(run.promise),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(ipc.runPlan).toHaveBeenCalled())
    // The dialog is answered, the uninstaller runs, and the person looks at the history meanwhile.
    open('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    await act(async () => {
      run.resolve(fixtures.results.uninstallFailed)
      await run.promise
    })
    const notice = (await screen.findByText(/A job ended while another screen was open\./)).closest('[role="status"]') as HTMLElement
    expect(notice.textContent).toContain('Uninstall')
    expect(notice.textContent).toContain('Failed')
    // It never looks like a success, and the words "verified removed" are not there.
    expect(notice.querySelector('.tone-success')).toBeNull()
    expect(notice.textContent).not.toMatch(/verified/i)
    // It stays when the person goes back, until it is dismissed.
    open('Applications')
    await screen.findByText('Lumavane Notes')
    expect(screen.getByText(/A job ended while another screen was open\./)).toBeTruthy()
    fireEvent.click(button('Dismiss'))
    expect(screen.queryByText(/A job ended while another screen was open\./)).toBeNull()
  })

  it('shows a refused run the same way, and leads to the history', async () => {
    const run = pending<RunOutcome>()
    const { ipc } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, listHistory: fixtures.history, discardPlan: null },
      (fake) => fake.runPlan.mockReturnValue(run.promise),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(ipc.runPlan).toHaveBeenCalled())
    open('Settings')
    await act(async () => {
      run.reject(errorCase('busy'))
      await run.promise.catch(() => {})
    })
    const notice = (await screen.findByText(/A job ended while another screen was open\./)).closest('[role="status"]') as HTMLElement
    expect(notice.textContent).toContain(t.errors.byCode.busy)
    fireEvent.click(within(notice).getByRole('button', { name: 'Show in History' }))
    expect(await screen.findByRole('table', { name: 'What SpiderCleaner did' })).toBeTruthy()
    expect(screen.queryByText(/A job ended while another screen was open\./)).toBeNull()
  })

  it('says nothing of the kind when the person stayed, or said no in the dialog', async () => {
    const run = pending<RunOutcome>()
    const { ipc } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, listHistory: fixtures.history },
      (fake) => fake.runPlan.mockResolvedValueOnce(fixtures.results.uninstallFailed).mockReturnValueOnce(run.promise),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await screen.findByRole('heading', { name: 'Not removed' })
    expect(screen.queryByText(/A job ended while another screen was open\./)).toBeNull()
    fireEvent.click(button('Done'))
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(ipc.runPlan).toHaveBeenCalledTimes(2))
    open('History')
    await act(async () => {
      run.resolve(fixtures.results.declined)
      await run.promise
    })
    expect(screen.queryByText(/A job ended while another screen was open\./)).toBeNull()
  })

  it('tells Rust to forget a plan whose run was refused', async () => {
    const { ipc } = renderApp(
      { listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, discardPlan: null },
      (fake) => fake.runPlan.mockRejectedValue(errorCase('job-running')),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode['job-running'])
    await waitFor(() => expect(ipc.discardPlan.mock.calls).toEqual([[fixtures.plans.uninstall.id]]))
  })

  it('forgets no plan when none was made', async () => {
    const { ipc } = renderApp({ listApps: fixtures.apps }, (fake) => fake.planUninstall.mockRejectedValue(errorCase('blocked')))
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await screen.findByRole('alert')
    expect(ipc.discardPlan).not.toHaveBeenCalled()
  })

  it('says so when the settings cannot be read, and reads them again when asked', async () => {
    const { ipc } = renderApp({}, (fake) => {
      fake.getSettings.mockRejectedValueOnce(errorCase('internal'))
      fake.updateState.mockRejectedValueOnce(errorCase('internal'))
    })
    open('Settings')
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(t.errors.byCode.internal)
    // Nothing is shown that was not read.
    expect(screen.queryByRole('switch', { name: 'Automatic updates' })).toBeNull()
    fireEvent.click(within(alert).getByRole('button', { name: 'Try again' }))
    expect(await screen.findByRole('switch', { name: 'Automatic updates' })).toBeTruthy()
    expect(screen.getByRole('radiogroup', { name: 'Appearance' })).toBeTruthy()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(ipc.getSettings).toHaveBeenCalledTimes(2)
    expect(ipc.updateState).toHaveBeenCalledTimes(2)
  })

  it('says so when "Check again" is refused, until it works', async () => {
    const { ipc } = renderApp({ appState: fixtures.state.readOnly, listApps: fixtures.apps }, (fake) =>
      fake.refreshState.mockRejectedValueOnce(errorCase('job-running')).mockResolvedValueOnce(fixtures.state.sample),
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Check again' }))
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(t.errors.byCode['job-running'])
    // The window still says that it only reads.
    expect(screen.getByText(t.banner.readOnly)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Check again' }))
    await waitFor(() => expect(screen.queryByText(t.banner.readOnly)).toBeNull())
    expect(screen.queryByRole('alert')).toBeNull()
    expect(ipc.refreshState).toHaveBeenCalledTimes(2)
  })
})

describe('a notice of the shell goes when it is no longer true', () => {
  const refusedRestart = () =>
    renderApp({ appState: fixtures.state.unavailableRelease, updateState: ready }, (fake) =>
      fake.updateRestart.mockRejectedValueOnce(errorCase('internal')).mockResolvedValue(null),
    )

  it('takes a refused "Restart to update" away when the person goes to another screen', async () => {
    refusedRestart()
    const nav = screen.getByRole('navigation', { name: 'Main' })
    fireEvent.click(await within(nav).findByRole('button', { name: 'Restart to update' }))
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode.internal)
    open('History')
    expect(screen.queryByRole('alert')).toBeNull()
    open('Settings')
    await screen.findByRole('switch', { name: 'Automatic updates' })
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('lets the person dismiss it, and takes it away when the restart is tried again', async () => {
    const { ipc } = refusedRestart()
    const nav = screen.getByRole('navigation', { name: 'Main' })
    const restart = await within(nav).findByRole('button', { name: 'Restart to update' })
    fireEvent.click(restart)
    const alert = await screen.findByRole('alert')
    fireEvent.click(within(alert).getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('alert')).toBeNull()

    ipc.updateRestart.mockRejectedValueOnce(errorCase('internal'))
    fireEvent.click(restart)
    await screen.findByRole('alert')
    // The second try works: the notice of the first is gone at once, not after the answer.
    fireEvent.click(restart)
    expect(screen.queryByRole('alert')).toBeNull()
    await waitFor(() => expect(ipc.updateRestart).toHaveBeenCalledTimes(3))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('does not hide a refused "Check again" behind an older notice', async () => {
    const { ipc } = renderApp(
      { appState: fixtures.state.readOnly, updateState: ready, listApps: fixtures.apps },
      (fake) => {
        fake.updateRestart.mockRejectedValue(errorCase('internal'))
        fake.refreshState.mockRejectedValue(errorCase('job-running'))
      },
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Restart to update' }))
    await screen.findByRole('alert')
    fireEvent.click(screen.getByRole('button', { name: 'Check again' }))
    await waitFor(() => expect(ipc.refreshState).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.getAllByRole('alert').map((alert) => alert.textContent)).toHaveLength(2))
    const texts = screen.getAllByRole('alert').map((alert) => alert.textContent ?? '')
    expect(texts.some((text) => text.includes(t.errors.byCode.internal))).toBe(true)
    expect(texts.some((text) => text.includes(t.errors.byCode['job-running']))).toBe(true)
  })
})

describe('what an uninstall said stays with its application', () => {
  it('shows nothing of a cancelled uninstall on the panel of another application', async () => {
    renderApp({ listApps: fixtures.apps, planUninstall: fixtures.plans.uninstall, runPlan: fixtures.results.declined })
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByText(t.job.declined)).toBeTruthy()
    // The same application again: the note stays.
    fireEvent.click(screen.getByText('Lumavane Notes', { selector: '.cell-title' }))
    expect(screen.getByText(t.job.declined)).toBeTruthy()
    fireEvent.click(screen.getByText('Fennick Terminal'))
    expect(screen.getByRole('heading', { level: 2, name: 'Fennick Terminal' })).toBeTruthy()
    expect(screen.queryByText(t.job.declined)).toBeNull()
  })

  it('shows nothing of a refused uninstall there either, also when the panel is opened with the keyboard', async () => {
    renderApp({ listApps: fixtures.apps }, (fake) => fake.planUninstall.mockRejectedValue(errorCase('blocked')))
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    expect((await screen.findByRole('alert')).textContent).toBe(t.blocker.sentence.running)
    const row = screen.getByText('Fennick Terminal').closest('tr')!
    fireEvent.keyDown(row, { key: 'Enter' })
    expect(screen.getByRole('heading', { level: 2, name: 'Fennick Terminal' })).toBeTruthy()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('takes the missing permission and its "Try again" away with it', async () => {
    const { ipc } = renderApp(
      {
        appState: fixtures.state.system,
        listApps: { ...fixtures.apps, sample: false },
        appDetail: fixtures.detail.offered,
        planUninstall: fixtures.plans.uninstall,
        discardPlan: null,
      },
      (fake) => fake.runPlan.mockRejectedValue(errorCase('permission-needed')),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    expect(await screen.findByText(t.access.notRemoved)).toBeTruthy()
    fireEvent.click(screen.getByText('Fennick Terminal'))
    expect(screen.getByRole('heading', { level: 2, name: 'Fennick Terminal' })).toBeTruthy()
    // Nothing says that Fennick Terminal could not be removed: nobody tried.
    expect(screen.queryByText(t.access.notRemoved)).toBeNull()
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
    expect(screen.queryByRole('button', { name: t.access.openSettings })).toBeNull()
    expect(ipc.planUninstall).toHaveBeenCalledTimes(1)
  })
})

describe('a window that was loaded again', () => {
  const UNSEEN = /A job ended that this window did not follow from its start\./
  // The history as Rust reports it, with the job of the running state in it.
  const runningJob = fixtures.state.running.job!
  const historyEntry = fixtures.history.jobs.find((job) => job.plan === runningJob.plan)!

  it('does not reload on the keys a web view reloads on, and still reads the list again with Ctrl and R', async () => {
    const { ipc } = renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table')
    // `fireEvent` answers false when the page took the key for itself.
    expect(fireEvent.keyDown(window, { key: 'F5' })).toBe(false)
    expect(fireEvent.keyDown(window, { key: 'F5', ctrlKey: true })).toBe(false)
    expect(fireEvent.keyDown(window, { key: 'F5', shiftKey: true })).toBe(false)
    expect(fireEvent.keyDown(window, { key: 'R', ctrlKey: true, shiftKey: true })).toBe(false)
    expect(fireEvent.keyDown(window, { key: 'r', metaKey: true, shiftKey: true })).toBe(false)
    expect(ipc.listApps).toHaveBeenCalledTimes(1)
    expect(fireEvent.keyDown(window, { key: 'r', ctrlKey: true })).toBe(false)
    await waitFor(() => expect(ipc.listApps).toHaveBeenCalledTimes(2))
    // Other keys stay with the web view.
    expect(fireEvent.keyDown(window, { key: 'F6' })).toBe(true)
    expect(fireEvent.keyDown(window, { key: 'r' })).toBe(true)
  })

  /**
   * Plays the web view's answer to "which place in the text is at this point". jsdom has neither of the two
   * questions. `how` names the one this web view knows. Returns what puts the document back.
   */
  function caretAt(place: () => { node: Node; offset: number } | null, how: 'position' | 'range' = 'position'): () => void {
    const doc = document as unknown as Record<string, unknown>
    const name = how === 'position' ? 'caretPositionFromPoint' : 'caretRangeFromPoint'
    doc[name] = () => {
      const at = place()
      if (!at) return null
      return how === 'position'
        ? { offsetNode: at.node, offset: at.offset }
        : { startContainer: at.node, startOffset: at.offset }
    }
    return () => {
      delete doc[name]
    }
  }

  /**
   * Plays the boxes the selected text is drawn in: jsdom has no layout and no `Range.getClientRects`. Every
   * range gets these boxes. Returns what puts the prototype back.
   */
  function boxesAt(boxes: () => Array<{ left: number; top: number; right: number; bottom: number }>): () => void {
    const proto = Range.prototype as unknown as Record<string, unknown>
    const before = Object.getOwnPropertyDescriptor(proto, 'getClientRects')
    proto.getClientRects = () =>
      boxes().map((box) => ({ ...box, x: box.left, y: box.top, width: box.right - box.left, height: box.bottom - box.top }))
    return () => {
      if (before) Object.defineProperty(proto, 'getClientRects', before)
      else delete proto.getClientRects
    }
  }
  /** One line of selected text, 80 wide and 16 high, at 100, 40. */
  const LINE = { left: 100, top: 40, right: 180, bottom: 56 }
  const ON_LINE = { clientX: 140, clientY: 48 }

  it('keeps the menu of the web view, which offers "Reload", to text fields and selected text', async () => {
    renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table')
    const name = screen.getByText('Lumavane Notes')
    expect(fireEvent.contextMenu(name)).toBe(false)
    expect(fireEvent.contextMenu(screen.getByRole('button', { name: 'Settings' }))).toBe(false)
    expect(fireEvent.contextMenu(screen.getByRole('searchbox'))).toBe(true)
    // Selected text can be copied from the menu.
    const selection = window.getSelection()!
    selection.selectAllChildren(name)
    const restore = caretAt(() => ({ node: name.firstChild!, offset: 3 }))
    const restoreBoxes = boxesAt(() => [LINE])
    try {
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
    } finally {
      restoreBoxes()
      restore()
      selection.removeAllRanges()
    }
  })

  it('opens that menu only where the selected text is drawn, not in the empty space beside it', async () => {
    renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table')
    const name = screen.getByText('Lumavane Notes')
    const text = name.firstChild!
    const selection = window.getSelection()!
    selection.selectAllChildren(name)
    // The web view names the end of the line for a point in the empty space after it: a place that lies in
    // the selection. Only the boxes tell the two apart.
    const restoreCaret = caretAt(() => ({ node: text, offset: text.textContent!.length }))
    let boxes = [LINE]
    const restoreBoxes = boxesAt(() => boxes)
    try {
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
      // Two pixels of slack on every side, no more.
      expect(fireEvent.contextMenu(name, { clientX: 182, clientY: 48 })).toBe(true)
      expect(fireEvent.contextMenu(name, { clientX: 98, clientY: 38 })).toBe(true)
      expect(fireEvent.contextMenu(name, { clientX: 140, clientY: 58 })).toBe(true)
      expect(fireEvent.contextMenu(name, { clientX: 183, clientY: 48 })).toBe(false)
      expect(fireEvent.contextMenu(name, { clientX: 97, clientY: 48 })).toBe(false)
      expect(fireEvent.contextMenu(name, { clientX: 140, clientY: 37 })).toBe(false)
      expect(fireEvent.contextMenu(name, { clientX: 140, clientY: 59 })).toBe(false)
      // The empty space of the same element, far to the right of the text.
      expect(fireEvent.contextMenu(name, { clientX: 400, clientY: 48 })).toBe(false)
      // A selection over two lines: either line counts, the space between their ends does not.
      boxes = [LINE, { left: 20, top: 56, right: 60, bottom: 72 }]
      expect(fireEvent.contextMenu(name, { clientX: 40, clientY: 64 })).toBe(true)
      expect(fireEvent.contextMenu(name, { clientX: 140, clientY: 66 })).toBe(false)
      // Boxes without any size (a line break in the selection) and no boxes at all: no menu.
      boxes = [{ left: 140, top: 48, right: 140, bottom: 48 }]
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
      boxes = []
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
      // The boxes alone are not enough either: the place in the text must lie in the selection.
      boxes = [LINE]
      restoreCaret()
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
    } finally {
      restoreBoxes()
      restoreCaret()
      selection.removeAllRanges()
    }
    // A web view that cannot be asked for the boxes: no menu on page text.
    selection.selectAllChildren(name)
    const again = caretAt(() => ({ node: text, offset: 3 }))
    try {
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
    } finally {
      again()
      selection.removeAllRanges()
    }
  })

  it('does not open that menu somewhere else because text is selected in another place', async () => {
    renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table')
    const name = screen.getByText('Lumavane Notes')
    const other = screen.getByText('Fennick Terminal')
    const text = name.firstChild!
    const selection = window.getSelection()!
    // One word of one name is selected, as with a double click.
    const range = document.createRange()
    range.setStart(text, 0)
    range.setEnd(text, 8)
    selection.removeAllRanges()
    selection.addRange(range)
    expect(selection.toString()).toBe('Lumavane')
    // Every click of this test is on the drawn line: what decides here is the place in the text.
    const restoreBoxes = boxesAt(() => [LINE])
    // The place a click reaches. First: inside the selected word.
    let place: { node: Node; offset: number } | null = { node: text, offset: 4 }
    for (const how of ['position', 'range'] as const) {
      const restore = caretAt(() => place, how)
      try {
        // On the selected text: the menu, for "Copy". Its two ends count, as they do for the web view.
        place = { node: text, offset: 4 }
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
        place = { node: text, offset: 0 }
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
        place = { node: text, offset: 8 }
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
        // On the same name, beside the selected word: no menu. The web view would show the menu of the
        // page there, with "Reload".
        place = { node: text, offset: 12 }
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
        // The web view names no place, or one in another document: no menu.
        place = null
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
        place = { node: document.implementation.createHTMLDocument('').body, offset: 0 }
        expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
        // Anywhere else: no menu, whatever place is named. Not on another row, a button, the table around
        // the name, or the page.
        place = { node: text, offset: 4 }
        expect(fireEvent.contextMenu(other, ON_LINE)).toBe(false)
        expect(fireEvent.contextMenu(screen.getByRole('button', { name: 'Settings' }), ON_LINE)).toBe(false)
        expect(fireEvent.contextMenu(screen.getByRole('table'), ON_LINE)).toBe(false)
        expect(fireEvent.contextMenu(document.body, ON_LINE)).toBe(false)
      } finally {
        restore()
      }
    }
    // A web view that cannot be asked for the place: no menu on page text. Copying by the keys still works.
    expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
    // A selection over two rows: the menu on a selected row, not on the table that holds both.
    const wide = document.createRange()
    const otherText = other.firstChild!
    // The list is sorted by name: the range runs from the upper row to the lower one.
    if (text.compareDocumentPosition(otherText) & Node.DOCUMENT_POSITION_FOLLOWING) {
      wide.setStart(text, 0)
      wide.setEnd(otherText, 7)
    } else {
      wide.setStart(otherText, 0)
      wide.setEnd(text, 8)
    }
    expect(wide.collapsed).toBe(false)
    selection.removeAllRanges()
    selection.addRange(wide)
    const restore = caretAt(() => ({ node: otherText, offset: 2 }))
    try {
      expect(fireEvent.contextMenu(other, ON_LINE)).toBe(true)
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(true)
      expect(fireEvent.contextMenu(wide.commonAncestorContainer.parentNode!, ON_LINE)).toBe(false)
    } finally {
      restore()
    }
    selection.removeAllRanges()
    // Text selected in the search field. WebView2 and WebKit report it to the page as a selection that has
    // text and no extent (seen in the real window on Windows). It opens the menu in the field only.
    const inField = { isCollapsed: true, rangeCount: 1, toString: () => 'notes', getRangeAt: () => document.createRange() }
    const spy = vi.spyOn(window, 'getSelection').mockReturnValue(inField as unknown as Selection)
    try {
      expect(fireEvent.contextMenu(screen.getByRole('searchbox'), ON_LINE)).toBe(true)
      expect(fireEvent.contextMenu(name, ON_LINE)).toBe(false)
      expect(fireEvent.contextMenu(screen.getByRole('heading', { level: 1 }), ON_LINE)).toBe(false)
    } finally {
      spy.mockRestore()
      restoreBoxes()
    }
  })

  it('shows how a job ended that was running when the window was loaded', async () => {
    expect(historyEntry.outcome).toBe('partial')
    const { ipc, events } = renderApp({ appState: fixtures.state.running, listApps: fixtures.apps, listHistory: fixtures.history })
    await screen.findByText(/Move to recovery folder: /)
    expect(screen.queryByText(UNSEEN)).toBeNull()
    expect(ipc.listHistory).not.toHaveBeenCalled()
    // The job ends. Its result went to the page that started it, which is gone.
    act(() => events.emit.appState(fixtures.state.sample))
    const notice = (await screen.findByText(UNSEEN)).closest('[role="status"]') as HTMLElement
    expect(notice.textContent).toContain('Move to recovery folder')
    expect(notice.textContent).toContain('Partly done')
    expect(notice.querySelector('.tone-success')).toBeNull()
    fireEvent.click(within(notice).getByRole('button', { name: 'Show in History' }))
    expect(await screen.findByRole('table', { name: 'What SpiderCleaner did' })).toBeTruthy()
    expect(screen.queryByText(UNSEEN)).toBeNull()
  })

  it('shows it also for a job that started after the load: the dialog was open when the window was loaded', async () => {
    const { events } = renderApp({ listApps: fixtures.apps, listHistory: fixtures.history })
    await screen.findByRole('table')
    act(() => events.emit.appState(fixtures.state.running))
    act(() => events.emit.appState(fixtures.state.sample))
    const notice = (await screen.findByText(UNSEEN)).closest('[role="status"]') as HTMLElement
    expect(notice.textContent).toContain('Partly done')
    fireEvent.click(within(notice).getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByText(UNSEEN)).toBeNull()
  })

  it('points to the history when the history does not name the job or cannot be read', async () => {
    const other = { jobs: fixtures.history.jobs.filter((job) => job.plan !== runningJob.plan) }
    for (const prepare of [
      (fake: Parameters<NonNullable<Parameters<typeof renderApp>[1]>>[0]) => void fake.listHistory.mockResolvedValue(other),
      (fake: Parameters<NonNullable<Parameters<typeof renderApp>[1]>>[0]) => void fake.listHistory.mockRejectedValue(errorCase('storage')),
    ]) {
      const { events } = renderApp({ appState: fixtures.state.running, listApps: fixtures.apps }, prepare)
      await screen.findByText(/Move to recovery folder: /)
      act(() => events.emit.appState(fixtures.state.sample))
      const notice = (await screen.findByText(UNSEEN)).closest('[role="status"]') as HTMLElement
      expect(notice.textContent).toContain(t.job.ended.unknownOutcome)
      // No outcome is made up.
      expect(notice.querySelector('.badge')).toBeNull()
      cleanup()
    }
  })

  it('says nothing of the kind about a job that a screen of this page started and shows', async () => {
    const run = pending<RunOutcome>()
    const plan = fixtures.plans.uninstall
    const { ipc, events } = renderApp(
      { listApps: fixtures.apps, planUninstall: plan, listHistory: fixtures.history },
      (fake) => fake.runPlan.mockReturnValue(run.promise),
    )
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    fireEvent.click(button('Uninstall...'))
    await waitFor(() => expect(ipc.runPlan).toHaveBeenCalled())
    expect(fixtures.state.starting.job!.plan).toBe(plan.id)
    act(() => events.emit.appState(fixtures.state.starting))
    act(() => events.emit.appState(fixtures.state.sample))
    await act(async () => {
      run.resolve(fixtures.results.uninstallFailed)
      await run.promise
    })
    await screen.findByRole('heading', { name: 'Not removed' })
    expect(screen.queryByText(UNSEEN)).toBeNull()
    expect(ipc.listHistory).not.toHaveBeenCalled()
  })
})

describe('structure a screen reader needs', () => {
  it('keeps the notices in a named region, and one first-level heading while a detail is open', async () => {
    renderApp({ appState: fixtures.state.readOnly, listApps: fixtures.apps })
    const region = await screen.findByRole('region', { name: 'Notices' })
    expect(within(region).getByText(t.banner.sample)).toBeTruthy()
    expect(within(region).getByText(t.banner.readOnly)).toBeTruthy()
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    // The detail has its own second-level heading. The heading of the screen is still in the page.
    expect(screen.getAllByRole('heading', { level: 1 }).map((h) => h.textContent)).toEqual(['Applications'])
    expect(screen.getByRole('heading', { level: 2, name: 'Lumavane Notes' })).toBeTruthy()
  })
})
