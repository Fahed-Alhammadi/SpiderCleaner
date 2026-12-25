import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { t } from '../src/text'
import { fixtures } from './fixtures'
import { renderApp } from './helpers'

afterEach(cleanup)

const DATA_ROUTES = ['Applications', 'Leftovers', 'Recovery', 'History']
const heading = () => screen.getByRole('heading', { level: 1 }).textContent

describe('the shell', () => {
  it('lists the five screens in order, without About', async () => {
    renderApp({ listApps: fixtures.apps })
    const nav = screen.getByRole('navigation', { name: 'Main' })
    const labels = within(nav)
      .getAllByRole('button')
      .map((b) => b.textContent)
    expect(labels).toEqual([...DATA_ROUTES, 'Settings'])
    expect(within(nav).queryByText(/About/)).toBeNull()
    await screen.findByRole('table')
  })

  it('reads the state after it listens, and builds the first screen from it', async () => {
    const { ipc } = renderApp({ listApps: fixtures.apps })
    expect(await screen.findByText('Lumavane Notes')).toBeTruthy()
    expect(ipc.appState).toHaveBeenCalledTimes(1)
    expect(ipc.updateState).toHaveBeenCalledTimes(1)
    expect(heading()).toBe('Applications')
    expect(screen.getByRole('button', { name: 'Applications' }).getAttribute('aria-current')).toBe('page')
  })

  it('says on every screen that the data is made up', async () => {
    renderApp({ listApps: fixtures.apps })
    for (const label of [...DATA_ROUTES, 'Settings']) {
      fireEvent.click(screen.getByRole('button', { name: label }))
      expect(await screen.findByText(t.banner.sample)).toBeTruthy()
    }
  })

  it('shows "Not available in this build" in a build that may not act, calls no list and shows no row', async () => {
    const { ipc, container } = renderApp({ appState: fixtures.state.unavailableRelease, updateState: fixtures.updates[1]! })
    for (const label of DATA_ROUTES) {
      fireEvent.click(screen.getByRole('button', { name: label }))
      expect(await screen.findByRole('heading', { name: 'Not available in this build' })).toBeTruthy()
      expect(screen.getByText(t.unavailable.body['no-adapter'])).toBeTruthy()
      expect(heading()).toBe(label)
      expect(container.querySelector('table')).toBeNull()
      expect(container.textContent).not.toMatch(/Lumavane|Sample data/)
      expect(screen.queryByRole('button', { name: 'Reset...' })).toBeNull()
    }
    for (const call of [ipc.listApps, ipc.listRemovals, ipc.listRecovery, ipc.listHistory, ipc.scanLeftovers]) {
      expect(call).not.toHaveBeenCalled()
    }
    // Settings and About still work.
    fireEvent.click(screen.getByRole('button', { name: 'Settings' }))
    expect(await screen.findByRole('switch', { name: 'Automatic updates' })).toBeTruthy()
    expect(screen.queryByText(t.settings.resetSample)).toBeNull()
  })

  it('does not say "Nothing was changed" where a start may have settled its own data first', () => {
    // Before either refusal a start may give the kept room back and settle a move that an earlier run left
    // unfinished. So both texts name what holds: no application, and none of the files of the person.
    for (const reason of ['disk-full', 'open-failed'] as const) {
      expect(t.unavailable.body[reason]).toContain('No application was changed, and none of your files was moved away or deleted.')
      expect(t.unavailable.body[reason]).not.toMatch(/nothing was changed/i)
    }
  })

  it('says that the disk is full after a start on a full disk, with what to do, and offers no reset', async () => {
    const { ipc, container } = renderApp({ appState: fixtures.state.unavailableDiskFull, updateState: fixtures.updates[1]! })
    for (const label of DATA_ROUTES) {
      fireEvent.click(screen.getByRole('button', { name: label }))
      expect(await screen.findByRole('heading', { name: 'The disk is full' })).toBeTruthy()
      const body = screen.getByText(t.unavailable.body['disk-full'])
      // The reason, what was not touched, and the cure. Not the general sentence. The sentence in the
      // middle is not "Nothing was changed": a start may give the kept room back and settle a move that an
      // earlier run left unfinished, before it meets the full disk.
      expect(body.textContent).toMatch(/no free space left/)
      expect(body.textContent).toMatch(/No application was changed, and none of your files was moved away or deleted\./)
      expect(body.textContent).not.toMatch(/Nothing was changed/)
      expect(body.textContent).toMatch(/Free some space, then quit SpiderCleaner and open it again\./)
      expect(screen.queryByRole('heading', { name: t.unavailable.heading['open-failed'] })).toBeNull()
      expect(container.textContent).not.toContain(t.unavailable.body['open-failed'])
      expect(container.querySelector('table')).toBeNull()
      expect(screen.queryByRole('button', { name: 'Reset...' })).toBeNull()
    }
    for (const call of [ipc.listApps, ipc.listRemovals, ipc.listRecovery, ipc.listHistory, ipc.scanLeftovers]) {
      expect(call).not.toHaveBeenCalled()
    }
    fireEvent.click(screen.getByRole('button', { name: 'Settings' }))
    expect(await screen.findByRole('switch', { name: 'Automatic updates' })).toBeTruthy()
    expect(screen.queryByText(t.settings.resetSample)).toBeNull()
  })

  it('offers a reset when the test folder of a development build is damaged', async () => {
    const { ipc } = renderApp({
      appState: fixtures.state.unavailableDamaged,
      resetSampleData: fixtures.state.confirmedDone,
      listApps: fixtures.apps,
    })
    expect(await screen.findByRole('heading', { name: 'The sample data cannot be opened' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Reset...' }))
    expect(await screen.findByText('Lumavane Notes')).toBeTruthy()
    expect(ipc.resetSampleData).toHaveBeenCalledTimes(1)
  })

  it('says that the window only reads while another process holds the lock', async () => {
    const { ipc } = renderApp({ appState: fixtures.state.readOnly, refreshState: fixtures.state.sample, listApps: fixtures.apps })
    expect(await screen.findByText(t.banner.readOnly)).toBeTruthy()
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    const uninstall = screen.getByRole('button', { name: 'Uninstall...' }) as HTMLButtonElement
    expect(uninstall.disabled).toBe(true)
    expect(screen.getByText(t.disabled.readOnly)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Check again' }))
    await waitFor(() => expect(screen.queryByText(t.banner.readOnly)).toBeNull())
    expect(ipc.refreshState).toHaveBeenCalledTimes(1)
    expect((screen.getByRole('button', { name: 'Uninstall...' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it('shows a damaged journal, and after a new one what was kept, taken in and left alone', async () => {
    const { ipc } = renderApp({
      appState: fixtures.state.journalDamaged,
      listApps: fixtures.apps,
      listRecovery: fixtures.recovery.journal,
      rebuildJournal: { status: 'done', state: fixtures.state.afterRebuild },
    })
    expect(await screen.findByText(t.banner.journalDamaged(12))).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Start a new journal...' }))
    expect(await screen.findByText('A new journal was started')).toBeTruthy()
    expect(ipc.rebuildJournal).toHaveBeenCalledTimes(1)
    expect(heading()).toBe('Recovery')
    expect(screen.getByText('The damaged journal was kept as journal.corrupt-1798100000000.jsonl.')).toBeTruthy()
    expect(screen.getByText('1 item was taken into the new journal.')).toBeTruthy()
    expect(screen.getByText('1 folder was left alone.')).toBeTruthy()
    expect(screen.queryByText(t.banner.journalDamaged(12))).toBeNull()
    // The sidebar counts what needs a person.
    expect(screen.getByRole('button', { name: /Recovery, 1 item needs attention/ })).toBeTruthy()
    // The notice goes when the screen is left.
    fireEvent.click(screen.getByRole('button', { name: 'History' }))
    fireEvent.click(screen.getByRole('button', { name: /Recovery/ }))
    await screen.findByRole('table')
    expect(screen.queryByText('A new journal was started')).toBeNull()
  })

  it('says so when the person declines the new journal', async () => {
    renderApp({ appState: fixtures.state.journalDamaged, listApps: fixtures.apps, rebuildJournal: fixtures.state.confirmedDeclined })
    fireEvent.click(await screen.findByRole('button', { name: 'Start a new journal...' }))
    expect(await screen.findByText(t.banner.rebuildDeclined)).toBeTruthy()
    expect(screen.getByText(t.banner.journalDamaged(12))).toBeTruthy()
  })

  it('shows the job strip while a job runs: the stage, the count and Cancel', async () => {
    const { ipc, events } = renderApp({ appState: fixtures.state.starting, listApps: fixtures.apps, cancelJob: true })
    // Rust reports a job only after the person said yes in its dialog. This one has started and the engine has
    // named no stage yet: the strip says so, and the job can be cancelled like any other.
    const strip = await screen.findByText('Uninstall: Preparing')
    expect(strip.getAttribute('role')).toBe('status')
    expect(screen.queryByText(t.job.confirming)).toBeNull()
    expect((screen.getByRole('button', { name: 'Cancel' }) as HTMLButtonElement).disabled).toBe(false)
    expect(screen.getByText('0 of 1')).toBeTruthy()

    act(() => events.emit.appState({ ...fixtures.state.running, job: { ...fixtures.state.running.job!, cancelRequested: false } }))
    expect(screen.getByRole('status').textContent).toBe('Move to recovery folder: Moving to the recovery folder')
    expect(screen.getByText('1 of 3')).toBeTruthy()
    // Escape never cancels a job.
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(ipc.cancelJob).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(ipc.cancelJob).toHaveBeenCalledTimes(1)

    act(() => events.emit.appState(fixtures.state.running))
    expect((screen.getByRole('button', { name: t.job.cancelRequested }) as HTMLButtonElement).disabled).toBe(true)
    act(() => events.emit.jobProgress({ ...fixtures.state.jobProgress, done: 2 }))
    expect(screen.getByText('2 of 3')).toBeTruthy()

    act(() => events.emit.appState(fixtures.state.sample))
    expect(screen.queryByText('2 of 3')).toBeNull()
  })

  it('opens About from the menu of the app', async () => {
    const { events } = renderApp({ listApps: fixtures.apps, aboutInfo: fixtures.about })
    await screen.findByRole('table')
    act(() => events.emit.navigate(fixtures.state.navigate))
    expect(await screen.findByRole('heading', { level: 1, name: 'About SpiderCleaner' })).toBeTruthy()
    const nav = screen.getByRole('navigation', { name: 'Main' })
    expect(within(nav).getByRole('button', { name: 'Settings' }).getAttribute('aria-current')).toBe('page')
  })

  it('says that it could not start when the app cannot be asked, and shows nothing else', async () => {
    const { ipc, container } = renderApp({}, (fake) => fake.appState.mockRejectedValue(new Error('no Tauri')))
    expect(await screen.findByRole('heading', { name: t.unavailable.startFailedHeading })).toBeTruthy()
    expect(container.querySelector('table')).toBeNull()
    expect(screen.queryByText(t.banner.sample)).toBeNull()
    expect(ipc.listApps).not.toHaveBeenCalled()
  })

  it('follows the Appearance setting', async () => {
    renderApp({ getSettings: fixtures.settings.changed, listApps: fixtures.apps })
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'))
    cleanup()
    renderApp({ getSettings: { ...fixtures.settings.changed, appearance: 'light' }, listApps: fixtures.apps })
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('light'))
  })

  it('offers "Restart to update" in the sidebar when an update is ready, and never restarts by itself', async () => {
    const ready = fixtures.updates.find((u) => u.state === 'ready')!
    const { ipc } = renderApp({ appState: fixtures.state.unavailableRelease, updateState: ready, updateRestart: null })
    const nav = screen.getByRole('navigation', { name: 'Main' })
    const button = await within(nav).findByRole('button', { name: 'Restart to update' })
    expect(ipc.updateRestart).not.toHaveBeenCalled()
    fireEvent.click(button)
    expect(ipc.updateRestart).toHaveBeenCalledTimes(1)
  })

  it('goes to a screen with Ctrl and a number, and reads the list again with Ctrl and R', async () => {
    const { ipc } = renderApp({ listApps: fixtures.apps, listHistory: fixtures.history })
    await screen.findByRole('table')
    fireEvent.keyDown(window, { key: 'r', ctrlKey: true })
    await waitFor(() => expect(ipc.listApps).toHaveBeenCalledTimes(2))
    fireEvent.keyDown(window, { key: '4', ctrlKey: true })
    await waitFor(() => expect(heading()).toBe('History'))
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }))
  })
})
