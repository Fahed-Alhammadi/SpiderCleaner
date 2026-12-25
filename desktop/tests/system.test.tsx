/**
 * The window on a real system (mode `system`): read-only entries with their reason, what an uninstall will
 * do, a missing permission explained where it showed, and places that could not be read.
 *
 * Two kinds of test, as in the other files: screens against the cases of the contract (what Rust really
 * sends), and whole flows on the stand-in backend, whose `system-*` scenarios play a real system with
 * made-up applications.
 */
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { App } from '../src/App'
import type { AppsView, Platform } from '../src/ipc'
import { createMockBackend, type MockPrompt, type Scenario } from '../src/mock/backend'
import { systemApps } from '../src/mock/sample'
import { t } from '../src/text'
import { fixtures } from './fixtures'
import { aPath, errorCase, renderApp } from './helpers'

afterEach(cleanup)

const button = (name: string | RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement

function start(scenario: Scenario, answer = true) {
  const prompts: MockPrompt[] = []
  const backend = createMockBackend({
    scenario,
    consent: (prompt) => {
      prompts.push(prompt)
      return answer
    },
  })
  const view = render(<App ipc={backend.ipc} events={backend.events} />)
  return { backend, prompts, ...view }
}

const openApp = async (name: string) => fireEvent.click(await screen.findByText(name))

/** The list of the contract, as a real system would send it. */
const realApps: AppsView = { ...fixtures.apps, sample: false }

describe('a real system, against the cases of the contract', () => {
  it('shows no sample banner and says what this system lists only', async () => {
    renderApp({ appState: fixtures.state.system, listApps: realApps })
    await screen.findByRole('table', { name: 'Installed applications' })
    expect(screen.queryByText(t.banner.sample)).toBeNull()
    expect(screen.getByText(t.apps.platformNote.linux)).toBeTruthy()
    cleanup()
    // Sample data has no such line: it is not a real system.
    renderApp({ listApps: fixtures.apps })
    await screen.findByRole('table', { name: 'Installed applications' })
    expect(screen.getByText(t.banner.sample)).toBeTruthy()
    for (const platform of ['macos', 'linux', 'windows'] as Platform[]) {
      expect(screen.queryByText(t.apps.platformNote[platform])).toBeNull()
    }
  })

  it('asks the adapter about the open application and offers nothing before it has answered', async () => {
    const { ipc } = renderApp({ appState: fixtures.state.system, listApps: realApps }, (fake) =>
      fake.appDetail.mockReturnValue(new Promise(() => {})),
    )
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.apps.detail.asking)).toBeTruthy()
    expect(button('Uninstall...').disabled).toBe(true)
    expect(ipc.appDetail).toHaveBeenCalledWith(fixtures.apps.apps[0]!.key)
    expect(ipc.planUninstall).not.toHaveBeenCalled()
  })

  it('shows an offered application with its way of uninstalling and where it is', async () => {
    const { ipc } = renderApp({
      appState: fixtures.state.system,
      listApps: realApps,
      appDetail: fixtures.detail.offered,
      planUninstall: fixtures.plans.uninstall,
      runPlan: fixtures.results.declined,
    })
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.method['mac-trash'])).toBeTruthy()
    expect(screen.getByText(aPath('/Applications/Lumavane Notes.app'))).toBeTruthy()
    // No checkbox for a way that has no system settings to remove.
    expect(screen.queryByRole('checkbox', { name: t.apps.detail.purge })).toBeNull()
    fireEvent.click(button('Uninstall...'))
    await waitFor(() =>
      expect(ipc.planUninstall).toHaveBeenCalledWith(fixtures.apps.apps[0]!.key, { removeSystemSettings: false }),
    )
  })

  it('lists a read-only application with one sentence per reason and no way to uninstall it', async () => {
    const { ipc } = renderApp({ appState: fixtures.state.system, listApps: realApps, appDetail: fixtures.detail.readOnly })
    await openApp('Ironbriar Shield')
    expect(await screen.findByText(t.apps.detail.listedOnly)).toBeTruthy()
    // `{ denied: 'security-product' }` is said with the sentence of that blocker.
    expect(screen.getByText(t.blocker.sentence['security-product'])).toBeTruthy()
    expect(screen.getByText(t.readOnly['not-owned-by-user'])).toBeTruthy()
    expect(screen.getByText(t.readOnly['installed-by-package'])).toBeTruthy()
    expect(button('Uninstall...').disabled).toBe(true)
    fireEvent.click(button('Uninstall...'))
    expect(ipc.planUninstall).not.toHaveBeenCalled()
  })

  it('Windows: says for whom an MSI product is installed as Windows Installer knows it, not as its entry lies', async () => {
    // Three products whose entries all lie in the list of the machine.
    const { container, ipc } = renderApp({
      appState: fixtures.state.systemWindows,
      listApps: fixtures.appsWindowsMsi,
      appDetail: fixtures.detail.notThisUser,
    })
    await screen.findByRole('table', { name: 'Installed applications' })
    const rows = [...container.querySelectorAll('tbody tr')].map((row) => [row.children[0]!.textContent, row.children[2]!.textContent])
    expect(rows).toEqual([
      ['Brightmere CalendarBrightmere', 'Windows Installer, All users'],
      ['Brightmere NotesBrightmere', 'Windows Installer, Not this user'],
      // This user alone is the usual case, and the list does not repeat it.
      ['Brightmere TasksBrightmere', 'Windows Installer'],
    ])
    const installedFor = () => {
      const fact = [...document.querySelectorAll('.panel .facts div')].find((row) => row.querySelector('dt')?.textContent === t.apps.detail.scope)
      return fact?.querySelector('dd')?.textContent
    }
    await openApp('Brightmere Tasks')
    expect(installedFor()).toBe('This user')
    fireEvent.click(button(t.apps.detail.close))
    await openApp('Brightmere Calendar')
    expect(installedFor()).toBe('All users')
    fireEvent.click(button(t.apps.detail.close))
    // The product of another user: one sentence why, and nothing to press.
    await openApp('Brightmere Notes')
    expect(installedFor()).toBe('Not this user')
    expect(await screen.findByText(t.readOnly['not-installed-for-this-user'])).toBeTruthy()
    expect(button('Uninstall...').disabled).toBe(true)
    fireEvent.click(button('Uninstall...'))
    expect(ipc.planUninstall).not.toHaveBeenCalled()
  })

  it('says so when the adapter could not be asked, and offers nothing', async () => {
    renderApp({ appState: fixtures.state.system, listApps: realApps }, (fake) =>
      fake.appDetail.mockRejectedValue(errorCase('system-failed')),
    )
    await openApp('Lumavane Notes')
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode['system-failed'])
    expect(button('Uninstall...').disabled).toBe(true)
  })

  it('does not ask the adapter in sample mode', async () => {
    const { ipc } = renderApp({ listApps: fixtures.apps })
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.apps.detail.whatHappens)).toBeTruthy()
    expect(ipc.appDetail).not.toHaveBeenCalled()
    expect(button('Uninstall...').disabled).toBe(false)
  })

  it('explains a missing permission where it showed, with "Open Settings" and "Try again"', async () => {
    const { ipc } = renderApp(
      {
        appState: fixtures.state.system,
        listApps: realApps,
        appDetail: fixtures.detail.offered,
        planUninstall: fixtures.plans.uninstall,
        discardPlan: null,
        openSettings: null,
      },
      (fake) => fake.runPlan.mockRejectedValue(errorCase('permission-needed')),
    )
    await openApp('Lumavane Notes')
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    expect(await screen.findByText(t.access.notRemoved)).toBeTruthy()
    expect(screen.getByText(t.access.explain['mac-app-management'])).toBeTruthy()
    fireEvent.click(button(t.access.openSettings))
    // The window names the permission. It never sends an address.
    await waitFor(() => expect(ipc.openSettings).toHaveBeenCalledWith('mac-app-management'))
    expect(await screen.findByText(t.access.opening)).toBeTruthy()
    fireEvent.click(button('Try again'))
    await waitFor(() => expect(ipc.planUninstall).toHaveBeenCalledTimes(2))
  })

  it('never says "no leftovers" while a place could not be read', async () => {
    const { ipc } = renderApp({
      appState: fixtures.state.system,
      listRemovals: fixtures.removals,
      scanLeftovers: fixtures.scanUnreadable,
      openSettings: null,
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Leftovers' }))
    fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
    expect(await screen.findByText(t.leftovers.unreadable('~/Library/Containers'))).toBeTruthy()
    expect(screen.getByRole('heading', { name: t.leftovers.unreadableHeading })).toBeTruthy()
    expect(screen.queryByText(t.leftovers.none)).toBeNull()
    expect(screen.queryByRole('heading', { name: t.leftovers.noneHeading })).toBeNull()
    expect(screen.getByText(t.access.explain['mac-full-disk-access'])).toBeTruthy()
    fireEvent.click(button(t.access.openSettings))
    await waitFor(() => expect(ipc.openSettings).toHaveBeenCalledWith('mac-full-disk-access'))
    // "Look again" reads the places once more.
    fireEvent.click(button(t.leftovers.scanAgain))
    await waitFor(() => expect(ipc.scanLeftovers).toHaveBeenCalledTimes(2))
  })

  it('shows leftovers without a way to move them where cleanup is off', async () => {
    renderApp({
      appState: fixtures.state.system,
      listRemovals: fixtures.removals,
      scanLeftovers: {
        ...fixtures.scan,
        cleanupAvailable: false,
        candidates: fixtures.scan.candidates.map((c) => ({ ...c, selectable: false, preselected: false })),
      },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Leftovers' }))
    fireEvent.click(await screen.findByRole('button', { name: /Lumavane Notes/ }))
    expect(await screen.findByText(t.leftovers.shownOnly)).toBeTruthy()
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    expect(button('Move to recovery folder...').disabled).toBe(true)
  })

  it('sends nobody to Launchpad, which macOS 26 no longer has: the App Store hint names the Finder', () => {
    // Apple's own guide for the App Store names Launchpad on macOS 15, the Apps view on macOS 26, and the
    // Finder (Applications, Move to Trash) on both. Only the last is true on every supported version.
    expect(t.readOnly['app-store']).toBe(
      'Installed from the App Store. Remove it in Finder: open Applications and move it to the Trash.',
    )
    expect(JSON.stringify(t)).not.toMatch(/Launchpad/)
  })

  it('has a sentence for every reason, every way of uninstalling and every permission', () => {
    // The lists of the contract and the texts cannot drift apart: `satisfies` checks the keys when it is
    // compiled, and this checks that each sentence is a whole one.
    for (const text of [...Object.values(t.readOnly), ...Object.values(t.method), ...Object.values(t.access.explain)]) {
      expect(text).toMatch(/^\S.*\.$/)
    }
    // An uninstall is described as what is checked afterwards, never as more.
    for (const text of Object.values(t.method)) expect(text).toContain('checks that')
  })
})

describe('the stand-in for a real system', () => {
  it('answers in the shapes of the contract', async () => {
    for (const [scenario, platform] of [
      ['system-macos', 'macos'],
      ['system-linux', 'linux'],
      ['system-windows', 'windows'],
    ] as [Scenario, Platform][]) {
      const { ipc } = createMockBackend({ scenario })
      const state = await ipc.appState()
      expect(Object.keys(state.engine).sort()).toEqual(Object.keys(fixtures.state.system.engine).sort())
      expect(state.engine).toMatchObject({ mode: 'system', platform, cleanupAvailable: true })
      const apps = await ipc.listApps()
      // Never called sample data, and the list carries nothing the contract does not have.
      expect(apps.sample).toBe(false)
      for (const app of apps.apps) expect(Object.keys(app).sort()).toEqual(Object.keys(fixtures.apps.apps[0]!).sort())
      for (const app of apps.apps) {
        const detail = await ipc.appDetail(app.key)
        expect(Object.keys(detail).sort()).toEqual(Object.keys(fixtures.detail.offered).sort())
        // Offered with a method, or listed only with a reason and a blocker in the list.
        expect(detail.method === null).toBe(detail.readOnly.length > 0)
        expect(app.blockers.length > 0).toBe(detail.readOnly.length > 0)
      }
      // Every system has both kinds.
      const offered = systemApps(platform).filter((app) => app.method)
      expect(offered.length).toBeGreaterThan(0)
      expect(offered.length).toBeLessThan(apps.apps.length)
      const plan = await ipc.planUninstall(offered[0]!.key, { removeSystemSettings: true })
      expect(Object.keys(plan).sort()).toEqual(Object.keys(fixtures.plans.uninstallApt).sort())
      expect(Object.keys(plan.preview!).sort()).toEqual(Object.keys(fixtures.plans.uninstallApt.preview!).sort())
      // Only apt has system settings to remove.
      expect(plan.preview!.options.removeSystemSettings).toBe(plan.preview!.method === 'apt-remove')
      await expect(ipc.resetSampleData()).rejects.toMatchObject({ code: 'sample-only' })
      if (platform !== 'macos') await expect(ipc.openSettings('mac-app-management')).rejects.toMatchObject({ code: 'link-unavailable' })
    }
    // The made-up system of a development build has nothing to add to its list.
    const sample = createMockBackend()
    const first = (await sample.ipc.listApps()).apps[0]!
    expect(await sample.ipc.appDetail(first.key)).toEqual({ key: first.key, readOnly: [], method: null, location: null })
    expect((await sample.ipc.planUninstall(first.key)).preview).toBeNull()
  })

  it('macOS: moves to the Trash, and names the place it could not read instead of calling it clean', async () => {
    const { prompts, backend } = start('system-macos')
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.method['mac-trash'])).toBeTruthy()
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts[0]!.body).toContain('moves the application to the Trash')
    expect(prompts[0]!.body).not.toContain('password')

    fireEvent.click(button('Look for leftovers'))
    expect(await screen.findByText(t.leftovers.unreadable('~/Library/Containers'))).toBeTruthy()
    expect(screen.queryByText(t.leftovers.none)).toBeNull()
    // What could be read is still offered.
    expect(await screen.findByRole('heading', { name: 'Leftovers of Lumavane Notes' })).toBeTruthy()
    fireEvent.click(button(t.access.openSettings))
    await waitFor(() => expect(backend.openedSettings).toEqual(['mac-full-disk-access']))
  })

  it('macOS: a refused move is explained in place, and nothing is called removed', async () => {
    const { backend, container } = start('system-macos')
    await openApp('Tidewick Mail')
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    const alert = await screen.findByRole('alert')
    expect(within(alert).getByText(t.access.notRemoved)).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Verified removed' })).toBeNull()
    fireEvent.click(button(t.access.openSettings))
    await waitFor(() => expect(backend.openedSettings).toEqual(['mac-app-management']))
    expect([...container.querySelectorAll('tbody .cell-title')].map((cell) => cell.textContent)).toContain('Tidewick Mail')
  })

  it('macOS: a running application is not offered, and nobody closes it', async () => {
    start('system-macos')
    await openApp('Saffrowell Chat')
    expect(await screen.findByText(t.readOnly.running)).toBeTruthy()
    expect(button('Uninstall...').disabled).toBe(true)
  })

  it('Linux: apt asks for the password once, and the choice to remove system settings reaches the dialog', async () => {
    const { prompts } = start('system-linux')
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.method['apt-remove'])).toBeTruthy()
    fireEvent.click(screen.getByRole('checkbox', { name: t.apps.detail.purge }))
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts[0]!.body).toContain('asks the package system to remove this package:\nlumavane-notes')
    expect(prompts[0]!.body).toContain('The system asks for your password once.')
    expect(prompts[0]!.body).toContain('Settings of the package for the whole system are removed too.')
  })

  it('Linux: a Flatpak of the user needs no password, and its data folder is the one place looked at', async () => {
    const { prompts } = start('system-linux')
    await openApp('Brightmere Calendar')
    expect(await screen.findByText(t.method['flatpak-user'])).toBeTruthy()
    expect(screen.queryByRole('checkbox', { name: t.apps.detail.purge })).toBeNull()
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts[0]!.body).not.toContain('password')
    fireEvent.click(button('Look for leftovers'))
    expect(await screen.findByText(aPath('~/.var/app/com.example.brightmere.Calendar'))).toBeTruthy()
    expect(screen.getAllByRole('checkbox')).toHaveLength(1)
  })

  it('Linux: an uninstall that no longer matches what was confirmed removes nothing and says so', async () => {
    const { container } = start('system-linux')
    await openApp('Quillmoor Writer')
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    expect((await screen.findByRole('alert')).textContent).toContain(t.errors.byCode['preview-changed'])
    expect([...container.querySelectorAll('tbody .cell-title')].map((cell) => cell.textContent)).toContain('Quillmoor Writer')
  })

  it('Linux: snaps, Flatpaks for all users and packages the system needs are listed only', async () => {
    start('system-linux')
    for (const [name, sentence] of [
      ['Cindervale Player', t.readOnly.snap],
      ['Tidewick Mail', t.readOnly['flatpak-system-wide']],
      ['Havenreef Sync', t.readOnly['would-remove-others']],
      ['Maplewick Files', t.readOnly['essential-package']],
      ['Ironbriar Firewall', t.blocker.sentence['security-product']],
    ] as const) {
      await openApp(name)
      expect(await screen.findByText(sentence)).toBeTruthy()
      expect(button('Uninstall...').disabled).toBe(true)
      fireEvent.click(button(t.apps.detail.close))
    }
  })

  it('Windows: the uninstaller runs, the install folder it left can be moved, a folder with its name cannot', async () => {
    const { prompts } = start('system-windows')
    expect(await screen.findByText(t.apps.platformNote.windows)).toBeTruthy()
    await openApp('Lumavane Notes')
    expect(await screen.findByText(t.method['windows-uninstaller'])).toBeTruthy()
    // Where it is installed is written from the home folder, as every other place: no account name in the window.
    const location = document.querySelector('.panel .facts .path')!
    expect(location.textContent).not.toMatch(/Users/)
    expect([...document.querySelectorAll('.panel .facts .path')].map((path) => path.textContent)).toContain(
      '~\\AppData\\Local\\Programs\\Lumavane Notes',
    )
    expect(document.querySelector('.panel .facts')!.textContent).toContain('Installed program')
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts[0]!.body).toContain('The uninstaller of the application opens.')
    // A per-user entry is never told that anybody will ask for administrator rights.
    expect(prompts[0]!.body).not.toContain('administrator')
    fireEvent.click(button('Look for leftovers'))
    // The folder the entry named: it can be chosen, it is never chosen from the start, and the reason is said.
    const folder = '~\\AppData\\Local\\Programs\\Lumavane Notes'
    const box = (await screen.findByRole('checkbox', { name: t.leftovers.selectLabel(folder) })) as HTMLInputElement
    expect(box.checked).toBe(false)
    expect(box.disabled).toBe(false)
    expect(screen.getByText(t.leftovers.why.installFolder)).toBeTruthy()
    // A folder that only has the application's name is shown and cannot be chosen.
    // It has no checkbox at all: the install folder is the only thing that can be chosen.
    expect(screen.getAllByRole('checkbox')).toHaveLength(1)
    expect(screen.getByText(t.leftovers.why.knownName)).toBeTruthy()
    expect(screen.queryByText(t.leftovers.none)).toBeNull()
    expect(screen.queryByText(t.leftovers.shownOnly)).toBeNull()
    // It moves into the recovery folder after the dialog, and can be put back from there.
    fireEvent.click(box)
    fireEvent.click(button(t.leftovers.move))
    expect(await screen.findByRole('heading', { name: t.leftovers.result.heading.completed })).toBeTruthy()
    expect(prompts[1]!.body).toContain(folder)
  })

  it('Windows: a folder in Program Files that stayed is named and never offered', async () => {
    start('system-windows')
    await openApp('Brightmere Calendar')
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    fireEvent.click(button('Look for leftovers'))
    expect(await screen.findByRole('heading', { name: t.leftovers.outsideHeading })).toBeTruthy()
    expect(screen.getByText(t.leftovers.outside('C:\\Program Files\\Brightmere Calendar'))).toBeTruthy()
    expect(screen.getByText(t.leftovers.outsideReason['needs-administrator'])).toBeTruthy()
    // Nothing can be chosen, and the screen does not say that nothing was left.
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    expect(screen.queryByText(t.leftovers.none)).toBeNull()
  })

  it('Windows: an MSI product of this user gets no hint about administrator rights, one for all users keeps it', async () => {
    const { prompts } = start('system-windows')
    await openApp('Cindervale Player')
    expect(await screen.findByText(t.method['windows-msi'])).toBeTruthy()
    const facts = document.querySelector('.panel .facts')!.textContent!
    expect(facts).toContain(`${t.apps.detail.scope}This user`)
    expect(facts).not.toContain('All users')
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts[0]!.body).toContain('Windows Installer removes the application.')
    expect(prompts[0]!.body).toContain('msiexec.exe /x {1B2C3D4E-5F60-4172-8394-A5B6C7D8E9F0}')
    expect(prompts[0]!.body).not.toContain('administrator')
    // What it left lies in a folder of its own choice: named, never offered, and not said to need an administrator.
    fireEvent.click(button('Look for leftovers'))
    expect(await screen.findByText(t.leftovers.outside('D:\\Programs\\Cindervale Player'))).toBeTruthy()
    expect(screen.getByText(t.leftovers.outsideReason['other-location'])).toBeTruthy()
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    cleanup()

    // The same kind of entry for a product for all users: exactly as before.
    const all = start('system-windows')
    await openApp('Brightmere Calendar')
    expect(await screen.findByText(t.method['windows-msi'])).toBeTruthy()
    expect(document.querySelector('.panel .facts')!.textContent).toContain(`${t.apps.detail.scope}All users`)
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(all.prompts[0]!.body).toContain('The uninstaller may ask for administrator rights by itself.')

    // The stand-in answers as the Rust side does.
    const { ipc } = createMockBackend({ scenario: 'system-windows' })
    const apps = (await ipc.listApps()).apps
    const own = apps.find((app) => app.name === 'Cindervale Player')!
    expect(own).toMatchObject({ key: { source: 'msi', scope: 'machine' }, installedFor: 'this-user', blockers: [] })
    expect((await ipc.planUninstall(own.key)).preview).toMatchObject({ elevation: 'none', installedFor: 'this-user' })
  })

  it('Windows: an MSI product of another user is listed with the reason and is never offered', async () => {
    start('system-windows')
    await openApp('Saffrowell Chat')
    expect(await screen.findByText(t.readOnly['not-installed-for-this-user'])).toBeTruthy()
    expect(document.querySelector('.panel .facts')!.textContent).toContain(`${t.apps.detail.scope}Not this user`)
    expect(button('Uninstall...').disabled).toBe(true)
    const { ipc } = createMockBackend({ scenario: 'system-windows' })
    const other = (await ipc.listApps()).apps.find((app) => app.name === 'Saffrowell Chat')!
    expect(other).toMatchObject({ installedFor: 'not-this-user', blockers: ['unsupported-source'] })
    expect((await ipc.appDetail(other.key)).readOnly).toEqual(['not-installed-for-this-user'])
    await expect(ipc.planUninstall(other.key)).rejects.toMatchObject({ code: 'blocked', detail: 'unsupported-source' })
  })

  it('Windows: an uninstaller that says done while the entry stays is "not verified", never "removed"', async () => {
    start('system-windows')
    await openApp('Tidewick Mail')
    fireEvent.click(await screen.findByRole('button', { name: 'Uninstall...' }))
    expect(await screen.findByRole('heading', { name: 'Removal not verified' })).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Verified removed' })).toBeNull()
  })

  it('Windows: an entry whose command is not safe to run, or that names no uninstaller, is listed only', async () => {
    start('system-windows')
    for (const [name, sentence] of [
      ['Quillmoor Writer', t.readOnly['unsafe-uninstall-command']],
      ['Havenreef Sync', t.readOnly['no-uninstaller']],
      ['Pixelgrove Paint', t.readOnly.duplicate],
      ['Ironbriar Shield', t.blocker.sentence['security-product']],
    ] as const) {
      await openApp(name)
      expect(await screen.findByText(sentence)).toBeTruthy()
      expect(button('Uninstall...').disabled).toBe(true)
      fireEvent.click(button(t.apps.detail.close))
    }
    // SpiderCleaner itself is in the list and is never offered.
    const { ipc } = createMockBackend({ scenario: 'system-windows' })
    const own = (await ipc.listApps()).apps.find((app) => app.name === 'SpiderCleaner')!
    expect(own.blockers).toEqual(['self-or-runtime'])
    await expect(ipc.planUninstall(own.key)).rejects.toMatchObject({ code: 'blocked', detail: 'self-or-runtime' })
  })
})
