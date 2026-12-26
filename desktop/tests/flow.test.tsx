/**
 * The flows on the sample backend: what a plain browser run does, end to end. The backend's `consent` stands
 * in for the native dialog of the app.
 */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { App } from '../src/App'
import { createMockBackend, dpkgRefusal, type MockOptions, type MockPrompt } from '../src/mock/backend'
import { manySampleApps } from '../src/mock/sample'
import { formatBytes } from '../src/format'
import sizesCase from '../contract/sizes.json'
import { t } from '../src/text'

// jsdom makes no `blob:` address. Each picture gets one that names its kind.
const realCreate = URL.createObjectURL
const realRevoke = URL.revokeObjectURL
let addresses = 0
let givenBack: string[] = []
beforeEach(() => {
  addresses = 0
  givenBack = []
  URL.createObjectURL = (blob: Blob) => `blob:test/${blob.type}/${(addresses += 1)}`
  URL.revokeObjectURL = (address: string) => void givenBack.push(address)
})
afterEach(() => {
  cleanup()
  URL.createObjectURL = realCreate
  URL.revokeObjectURL = realRevoke
})

function start(options: MockOptions = {}) {
  const prompts: MockPrompt[] = []
  const backend = createMockBackend({
    consent: (prompt) => {
      prompts.push(prompt)
      return true
    },
    ...options,
  })
  const view = render(<App ipc={backend.ipc} events={backend.events} />)
  return { backend, prompts, ...view }
}

const button = (name: string | RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement
const nav = (label: string | RegExp) => fireEvent.click(button(label))
const names = (container: HTMLElement) => [...container.querySelectorAll('tbody .cell-title')].map((cell) => cell.textContent)

async function uninstall(name: string) {
  fireEvent.click(await screen.findByText(name))
  fireEvent.click(button('Uninstall...'))
}

describe('the flow on the sample backend', () => {
  it('shows the icon of each application in the list, the panel, the result, the leftovers, Recovery and History', async () => {
    const { container } = start()
    await screen.findByRole('table', { name: 'Installed applications' })
    const rowOf = (name: string) => [...container.querySelectorAll('tbody tr')].find((row) => row.querySelector('.cell-title')?.textContent === name)!
    const iconOf = (box: Element) => box.querySelector('.app-icon') as HTMLElement
    const srcOf = (box: Element) => (box.querySelector('img.app-icon') as HTMLImageElement | null)?.getAttribute('src') ?? null
    // The pictures arrive after the list. Until then, and for the one application without an icon: the tile.
    await waitFor(() => expect(container.querySelectorAll('tbody img.app-icon')).toHaveLength(13))
    expect(container.querySelectorAll('tbody tr')).toHaveLength(14)
    const printer = iconOf(rowOf('Maplewick Print Driver'))
    expect([printer.tagName, printer.dataset.letter, printer.getAttribute('aria-hidden')]).toEqual(['SPAN', 'M', 'true'])
    const calendar = srcOf(rowOf('Brightmere Calendar'))!
    expect(calendar).toMatch(/^blob:test\/image\/svg\+xml\//)
    expect(srcOf(rowOf('Brightmere Tasks'))).not.toBe(calendar)
    // Its own row: the icon of the app.
    expect(srcOf(rowOf('SpiderCleaner'))).toMatch(/^blob:test\/image\/png\//)
    for (const image of container.querySelectorAll('img.app-icon')) expect(image.getAttribute('alt')).toBe('')

    fireEvent.click(screen.getByText('Maplewick Print Driver'))
    expect(iconOf(container.querySelector('.panel')!).className).toBe('app-icon app-icon-panel app-icon-none')
    fireEvent.click(screen.getByText('Brightmere Calendar'))
    expect(container.querySelector('.panel img.app-icon-panel')!.getAttribute('src')).toBe(calendar)

    // The application is gone after the uninstall. Its picture is the one that was read before.
    fireEvent.click(button('Uninstall...'))
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    await waitFor(() => expect(names(container)).not.toContain('Brightmere Calendar'))
    expect(container.querySelector('.result img.app-icon-result')!.getAttribute('src')).toBe(calendar)

    nav('Look for leftovers')
    const heading = await screen.findByRole('heading', { name: 'Leftovers of Brightmere Calendar' })
    expect(srcOf(heading.parentElement!)).toBe(calendar)
    expect(iconOf(heading.parentElement!).className).toBe('app-icon app-icon-result')
    expect(srcOf(screen.getByRole('button', { name: /Brightmere Calendar/ }))).toBe(calendar)

    nav('Move to recovery folder...')
    await screen.findByRole('heading', { name: 'Moved to the recovery folder' })
    nav('Open Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect([...container.querySelectorAll('tbody tr')].map(srcOf)).toEqual([calendar, calendar])

    nav('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    expect([...container.querySelectorAll('tbody tr')].map(srcOf)).toEqual([calendar, calendar])
    // One picture each was made at first, whatever page showed it. The list was read anew once, after the
    // uninstall: the twelve applications that were still in it were asked again, and each new picture took
    // the place of its old one. The removed application was not asked again: its picture is the first one.
    expect(addresses).toBe(13 + 12)
    expect(new Set(givenBack).size).toBe(12)
    expect(givenBack).not.toContain(calendar)
  })

  it('shows the size of each sample application in the list, and what the open one keeps in its details', async () => {
    // What the Rust side answers for the sample system. The numbers are its own: nothing here repeats one.
    const told = sizesCase.macos as Record<
      string,
      { size: { bytes: number | null; complete: boolean }; data: { state: string; places: { displayPath: string; bytes: number | null }[]; totalBytes: number; complete: boolean } }
    >
    const wordsOf = ({ bytes, complete }: { bytes: number | null; complete: boolean }) =>
      bytes === null ? 'Not known' : complete ? formatBytes(bytes) : `more than ${formatBytes(bytes)}`
    const { backend, container } = start()
    await screen.findByRole('table', { name: 'Installed applications' })
    const rowOf = (name: string) => [...container.querySelectorAll('tbody tr')].find((row) => row.querySelector('.cell-title')?.textContent === name)!
    const sizeOf = (name: string) => rowOf(name).querySelector('td.col-size')!.textContent
    await waitFor(() => expect([...container.querySelectorAll('tbody td.col-size')].filter((cell) => cell.textContent === '')).toEqual([]))
    // Every row shows the size of contract/sizes.json, in the words of the Leftovers page.
    const { apps } = await backend.ipc.listApps()
    expect(apps).toHaveLength(14)
    for (const app of apps) {
      expect(sizeOf(app.name), app.name).toBe(wordsOf(told[app.key.id]!.size))
    }
    const notesSize = wordsOf(told['com.example.lumavane.notes']!.size)
    expect(notesSize).toMatch(/^\d+(\.\d)? [kMG]B$/)
    expect(sizeOf('Lumavane Notes')).toBe(notesSize)
    // The one application without a size has the dash, the one that could not be read to the end says so.
    expect(told['com.example.maplewick.printdriver']!.size.bytes).toBeNull()
    expect(sizeOf('Maplewick Print Driver')).toBe('Not known')
    expect(rowOf('Maplewick Print Driver').querySelector('td.col-size .size-none[aria-hidden="true"]')).not.toBeNull()
    expect(container.querySelectorAll('tbody .size-none')).toHaveLength(1)
    expect(told['fennick-terminal']!.size.complete).toBe(false)
    expect(sizeOf('Fennick Terminal')).toMatch(/^more than \d+(\.\d)? [kMG]B$/)
    expect(container.querySelectorAll('tbody .size-bound')).toHaveLength(1)

    const fact = (label: string) =>
      [...container.querySelectorAll('.panel .facts dt')].find((term) => term.textContent === label)?.nextElementSibling?.textContent ?? null
    const places = () => [...container.querySelectorAll('.panel .keeps-places li')].map((row) => [row.querySelector('.path')!.textContent, row.querySelector('.keeps-size')!.textContent])
    // Lumavane Notes: its size, the sum of what it keeps, and each place.
    fireEvent.click(screen.getByText('Lumavane Notes'))
    expect(fact('Size')).toBe(notesSize)
    const notes = told['com.example.lumavane.notes']!.data
    expect(notes.state).toBe('measured')
    expect(notes.places.length).toBeGreaterThan(1)
    // The sum is a lower bound when a place was not measured, and such a place says so.
    const sum = wordsOf({ bytes: notes.totalBytes, complete: notes.complete })
    await waitFor(() => expect(fact('Data it keeps')).toBe(`${sum} in ${notes.places.length} places`))
    expect(places()).toEqual(notes.places.map((place) => [place.displayPath, place.bytes === null ? 'Not measured' : formatBytes(place.bytes)]))
    expect(notes.complete).toBe(notes.places.every((place) => place.bytes !== null))
    expect(container.querySelector('.panel .keeps')!.querySelectorAll('button, input, a')).toHaveLength(0)
    // A package and a Homebrew cask: the size, or that it is not known, and not a word about data.
    fireEvent.click(screen.getByText('Maplewick Print Driver'))
    expect(fact('Size')).toBe('Not known')
    expect(places()).toEqual([])
    expect(told['com.example.maplewick.printdriver']!.data.state).toBe('unsupported')
    fireEvent.click(screen.getByText('Fennick Terminal'))
    expect(fact('Size')).toBe(wordsOf(told['fennick-terminal']!.size))
    expect(told['fennick-terminal']!.data.state).toBe('unsupported')
    await waitFor(() => expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('Fennick Terminal'))
    expect(fact('Data it keeps')).toBeNull()
    expect(container.querySelector('.panel .keeps')).toBeNull()

    // After its uninstall an application is gone from the list, with its size.
    await uninstall('Brightmere Calendar')
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(container.querySelector('.panel .keeps')).toBeNull()
    await waitFor(() => expect(names(container)).not.toContain('Brightmere Calendar'))
    expect(container.querySelectorAll('tbody tr')).toHaveLength(13)
    // The others keep their numbers through the new reading of the list.
    expect(sizeOf('Lumavane Notes')).toBe(notesSize)
    expect(await backend.ipc.appSize(apps.find((app) => app.name === 'Brightmere Calendar')!.key)).toEqual({ bytes: null, complete: true })
  })

  it('keeps the picture on the result page of an uninstall that failed', async () => {
    const { container } = start()
    await screen.findByRole('table', { name: 'Installed applications' })
    await waitFor(() => expect(container.querySelectorAll('tbody img.app-icon')).toHaveLength(13))
    await uninstall('Quillmoor Writer')
    expect(await screen.findByRole('heading', { name: 'Not removed' })).toBeTruthy()
    const shown = container.querySelector('.result img.app-icon-result')!.getAttribute('src')
    expect(shown).toMatch(/^blob:test\/image\/svg\+xml\//)
    const row = [...container.querySelectorAll('tbody tr')].find((entry) => entry.querySelector('.cell-title')?.textContent === 'Quillmoor Writer')
    if (row) expect(row.querySelector('img.app-icon')!.getAttribute('src')).toBe(shown)
  })

  it('uninstalls, verifies, finds leftovers, moves them, restores one and deletes the rest', async () => {
    // The leftovers are the ones of the sample system of a development run (contract/sample.json).
    const cache = '~/Library/Caches/com.example.brightmere.calendar'
    const storage = '~/Library/HTTPStorages/com.example.brightmere.calendar'
    const settings = '~/Library/Preferences/com.example.brightmere.calendar.plist'
    const { container, prompts } = start()
    await uninstall('Brightmere Calendar')
    expect(await screen.findByRole('heading', { name: 'Verified removed' })).toBeTruthy()
    expect(prompts).toHaveLength(1)
    expect(prompts[0]!.title).toBe('Uninstall Brightmere Calendar?')
    await waitFor(() => expect(names(container)).not.toContain('Brightmere Calendar'))
    expect(names(container)).toContain('Brightmere Tasks')

    nav('Look for leftovers')
    expect(await screen.findByRole('heading', { name: 'Leftovers of Brightmere Calendar' })).toBeTruthy()
    // The two caches start out chosen, as in the window of a development run.
    expect(screen.getByText('2 chosen, 155.6 kB')).toBeTruthy()
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${settings}` }))
    nav('Move to recovery folder...')
    expect(await screen.findByRole('heading', { name: 'Moved to the recovery folder' })).toBeTruthy()
    expect(screen.getByText('3 of 3 moved')).toBeTruthy()
    expect(prompts[1]!.title).toBe('Move 3 leftovers of Brightmere Calendar to the recovery folder?')
    expect(prompts[1]!.body).toContain(cache)

    nav('Open Recovery')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(screen.getByText('3 items, 159.2 kB. Space is freed only when an item is deleted for good.')).toBeTruthy()

    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${settings}` }))
    nav('Restore...')
    expect(await screen.findByRole('heading', { name: 'Put back' })).toBeTruthy()
    expect(screen.getByText('1 of 1 put back')).toBeTruthy()
    nav('Done')

    fireEvent.click(await screen.findByRole('checkbox', { name: `Choose ${cache}` }))
    fireEvent.click(screen.getByRole('checkbox', { name: `Choose ${storage}` }))
    nav('Delete for good...')
    expect(await screen.findByRole('heading', { name: 'Deleted for good' })).toBeTruthy()
    expect(prompts[3]!.body).toContain('This cannot be undone.')
    nav('Done')
    expect(await screen.findByText('The recovery folder is empty.')).toBeTruthy()

    nav('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    expect([...container.querySelectorAll('tbody tr')].map((row) => row.children[2]!.textContent)).toEqual([
      'Delete for good',
      'Restore',
      'Move to recovery folder',
      'Uninstall',
    ])

    // The restored settings file is a leftover again. The deleted caches are gone for good in the sample.
    nav('Leftovers')
    fireEvent.click(await screen.findByRole('button', { name: /Brightmere Calendar/ }))
    expect(await screen.findByRole('checkbox', { name: `Choose ${settings}` })).toBeTruthy()
    expect(screen.queryByRole('checkbox', { name: `Choose ${cache}` })).toBeNull()
  })

  it('offers no Recovery after a move that moved nothing, and calls the job skipped', async () => {
    const cache = '~/Library/Caches/com.example.brightmere.calendar'
    const { backend, container } = start()
    await uninstall('Brightmere Calendar')
    await screen.findByRole('heading', { name: 'Verified removed' })
    nav('Look for leftovers')
    await screen.findByRole('heading', { name: 'Leftovers of Brightmere Calendar' })
    // A program runs from the one folder that is moved (as seen on Windows).
    backend.markInUse(cache)
    fireEvent.click(screen.getByRole('checkbox', { name: 'Choose ~/Library/HTTPStorages/com.example.brightmere.calendar' }))
    expect(screen.getByText('1 chosen, 77.8 kB')).toBeTruthy()
    nav('Move to recovery folder...')
    expect(await screen.findByRole('heading', { name: 'Nothing was moved' })).toBeTruthy()
    expect(screen.getByText('0 of 1 moved')).toBeTruthy()
    expect(screen.getByText(t.skip['in-use'])).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Open Recovery' })).toBeNull()
    nav('Done')
    nav('History')
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    expect([...container.querySelectorAll('tbody tr')].map((row) => [row.children[2]!.textContent, row.children[4]!.textContent])).toEqual([
      ['Move to recovery folder', 'Skipped'],
      ['Uninstall', 'Completed'],
    ])
    expect(container.textContent).not.toContain('Failed')
  })

  it('shows in the window the plan number that the dialog shows', async () => {
    let seen = ''
    let answer!: (yes: boolean) => void
    const { prompts } = start({
      consent: (prompt) => {
        seen = prompt.body
        return new Promise<boolean>((resolve) => (answer = resolve))
      },
    })
    expect(prompts).toHaveLength(0)
    await uninstall('Tidewick Mail')
    const tag = await screen.findByText(/^Plan [0-9a-f]{8}$/)
    expect(seen.endsWith(tag.textContent!)).toBe(true)
    expect(screen.getAllByText(t.job.confirming).length).toBeGreaterThan(0)
    // While the dialog is open nothing else can be started.
    expect(screen.queryByRole('button', { name: 'Uninstall...' })).toBeNull()
    answer(false)
    expect(await screen.findByText(t.job.declined)).toBeTruthy()
  })

  it('changes nothing after a no', async () => {
    const { container } = start({ consent: () => false })
    await uninstall('Lumavane Notes')
    expect(await screen.findByText(t.job.declined)).toBeTruthy()
    expect(names(container)).toContain('Lumavane Notes')
    nav('History')
    expect(await screen.findByText('Nothing has been done yet.')).toBeTruthy()
    nav('Leftovers')
    expect(await screen.findByText(t.leftovers.empty)).toBeTruthy()
  })

  it('words each way an uninstall can go wrong as what it is, never as verified', async () => {
    const cases: [string, string, string][] = [
      ['Quillmoor Writer', 'Not removed', t.apps.result.reason['native-failed']],
      ['Havenreef Sync', 'Removal not verified', t.apps.result.reason['still-installed']],
      ['Pixelgrove Paint', 'Removal not verified', t.apps.result.reason['needs-restart']],
      ['Cindervale Player', 'Not removed', t.apps.result.reason.cancelled],
    ]
    const { container } = start()
    for (const [name, heading, sentence] of cases) {
      await uninstall(name)
      expect(await screen.findByRole('heading', { name: heading })).toBeTruthy()
      expect(screen.getByText(sentence)).toBeTruthy()
      expect(screen.getByText(t.apps.result.noLeftovers)).toBeTruthy()
      expect(container.textContent).not.toMatch(/verified removed/i)
      nav('Done')
      await waitFor(() => expect(names(container)).toContain(name))
    }
    nav('Leftovers')
    expect(await screen.findByText(t.leftovers.empty)).toBeTruthy()

    // The uninstall that waits for a restart ends when the restart is played. No leftovers are offered for it.
    nav('Settings')
    fireEvent.click(await screen.findByRole('button', { name: 'Play restart' }))
    expect(await screen.findByText('The restart was played. 1 application was removed.')).toBeTruthy()
    nav('Applications')
    await screen.findByRole('table')
    await waitFor(() => expect(names(container)).not.toContain('Pixelgrove Paint'))
    nav('Leftovers')
    expect(await screen.findByText(t.leftovers.empty)).toBeTruthy()
  })

  it('refuses to plan an uninstall of a blocked application even if asked', async () => {
    const { backend } = start()
    const apps = await backend.ipc.listApps()
    const shield = apps.apps.find((app) => app.name === 'Ironbriar Shield')!
    await expect(backend.ipc.planUninstall(shield.key)).rejects.toMatchObject({ code: 'blocked', detail: 'security-product' })
    await expect(backend.ipc.runPlan('00000000000000000000000000000000')).rejects.toMatchObject({ code: 'unknown-plan' })
  })

  it('skips changed content in a purge, then deletes it only after the review', async () => {
    const { backend, prompts } = start({ seeded: true })
    nav(/^Recovery/)
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    backend.markChanged('00000000000000000000000000000031')
    fireEvent.click(screen.getByRole('checkbox', { name: 'Choose ~/Library/Caches/com.example.lumavane.notes' }))
    nav('Delete for good...')
    expect(await screen.findByRole('heading', { name: 'Nothing was deleted' })).toBeTruthy()
    expect(screen.getByText(t.action.purgeStale)).toBeTruthy()
    nav('Review changed content...')
    expect(await screen.findByRole('heading', { name: 'Deleted for good' })).toBeTruthy()
    expect(prompts.at(-1)!.title).toBe('Delete 1 changed items for good?')
    nav('Done')
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(screen.queryByRole('checkbox', { name: 'Choose ~/Library/Caches/com.example.lumavane.notes' })).toBeNull()
    expect(screen.getByRole('checkbox', { name: 'Choose ~/Library/Preferences/com.example.lumavane.notes.plist' })).toBeTruthy()
  })

  it('can cancel a running job between two steps, and says what was not done', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      const { backend } = start({ seeded: true, stepMs: 40 })
      nav(/^Recovery/)
      await screen.findByRole('table', { name: 'Items in the recovery folder' })
      fireEvent.click(screen.getByRole('checkbox', { name: 'Choose all items that can be chosen' }))
      nav('Restore...')
      fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
      expect(await screen.findByRole('heading', { name: 'Cancelled' })).toBeTruthy()
      expect((await backend.ipc.appState()).job).toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('starts a new journal from the banner and lists the items again', async () => {
    const { prompts } = start({ scenario: 'journal-damaged' })
    nav(/^Recovery/)
    await screen.findByRole('table', { name: 'Items in the recovery folder' })
    expect(screen.queryByRole('checkbox')).toBeNull()
    nav('Start a new journal...')
    expect(await screen.findByText('A new journal was started')).toBeTruthy()
    expect(prompts[0]!.title).toBe('Start a new recovery journal?')
    expect(await screen.findByRole('checkbox', { name: 'Choose ~/Library/Caches/com.example.lumavane.notes' })).toBeTruthy()
  })

  it('says that the disk is full when the app could not open its data for that, on every screen with a list', async () => {
    const { container, backend } = start({ scenario: 'disk-full' })
    for (const label of ['Applications', /^Leftovers/, /^Recovery/, 'History']) {
      nav(label)
      expect(await screen.findByRole('heading', { name: 'The disk is full' })).toBeTruthy()
      expect(screen.getByText(t.unavailable.body['disk-full'])).toBeTruthy()
    }
    expect(container.textContent).not.toMatch(/Lumavane|Sample data|could not open your home folder/)
    expect(screen.queryByRole('button', { name: 'Reset...' })).toBeNull()
    await expect(backend.ipc.listApps()).rejects.toMatchObject({ code: 'unavailable' })
  })

  it('Linux: shows every line of what dpkg said after a refused removal, and the package stays listed', async () => {
    const { container } = start({ scenario: 'system-linux', fails: 'lumavane-notes' })
    fireEvent.click(await screen.findByText('Lumavane Notes'))
    // On a real system the button waits for what the uninstall will do.
    expect(await screen.findByText(t.method['apt-remove'])).toBeTruthy()
    nav('Uninstall...')
    expect(await screen.findByRole('heading', { name: 'Not removed' })).toBeTruthy()
    expect(screen.getByText(t.apps.result.reason['native-failed'])).toBeTruthy()
    expect(screen.getByText('Exit code 1')).toBeTruthy()
    const said = [...container.querySelectorAll('.said .path')].map((p) => p.textContent)
    // The whole text in one block, with its line ends: the style sheet keeps them (`.said .path`).
    expect(said).toEqual(['Exit code 1', dpkgRefusal('lumavane-notes')])
    expect(said[1]).toContain('The package is still installed. dpkg keeps a note')
    expect(said[1]!.split('\n')).toHaveLength(5)
    expect(container.textContent).not.toMatch(/verified removed/i)
    expect(screen.queryByRole('button', { name: 'Look for leftovers' })).toBeNull()
    nav('Done')
    expect(names(container)).toContain('Lumavane Notes')
  })

  it('never shows a sample application in a release build', async () => {
    const { container, backend } = start({ scenario: 'release' })
    expect(await screen.findByRole('heading', { name: 'Not available in this build' })).toBeTruthy()
    expect(container.textContent).not.toMatch(/Lumavane|Sample data/)
    await expect(backend.ipc.listApps()).rejects.toMatchObject({ code: 'unavailable' })
    await expect(backend.ipc.resetSampleData()).rejects.toMatchObject({ code: 'sample-only' })
  })
})

describe('a long list', () => {
  it('stays usable with 300 applications: one tab stop, keys, search', async () => {
    const { container } = start({ apps: manySampleApps(300) })
    await screen.findByRole('table')
    const rows = [...container.querySelectorAll('tbody tr')] as HTMLElement[]
    expect(rows).toHaveLength(300)
    expect(screen.getByText('300 applications')).toBeTruthy()
    // Tab reaches the table once, not three hundred times.
    expect(rows.filter((row) => row.tabIndex === 0)).toHaveLength(1)
    rows[0]!.focus()
    for (let i = 0; i < 5; i += 1) fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(rows[5])
    fireEvent.keyDown(document.activeElement!, { key: 'End' })
    expect(document.activeElement).toBe(rows[299])
    expect(rows.filter((row) => row.tabIndex === 0)).toEqual([rows[299]])
    fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe(rows[299]!.querySelector('.cell-title')!.textContent)

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'application 250' } })
    expect(container.querySelectorAll('tbody tr')).toHaveLength(1)
    expect(screen.getByText('1 of 300 applications')).toBeTruthy()
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'sample publisher 3' } })
    expect(container.querySelectorAll('tbody tr').length).toBeGreaterThan(20)
  })
})
