/**
 * The icon of an application (`src/AppIcon.tsx`): the letter tile first, the picture when it arrived, and
 * never more than four calls at a time. jsdom makes no `blob:` address, so the tests bring their own.
 */
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ANSWER_WITHIN_MS, AppIcon, forgetMissingIcons, IconSource, MAX_AT_ONCE, refreshIcons, type IconLoader } from '../src/AppIcon'
import type { AppKey } from '../src/ipc'
import { internalError, pending, renderApp } from './helpers'
import { fixtures } from './fixtures'

const key = (id: string): AppKey => ({ source: 'app-bundle', scope: 'current-user', id })
const picture = () => new Blob(['<svg xmlns="x"/>'], { type: 'image/svg+xml' })
const tiles = (container: HTMLElement) => [...container.querySelectorAll('.app-icon-none')] as HTMLElement[]
const pictures = (container: HTMLElement) => [...container.querySelectorAll('img.app-icon')] as HTMLImageElement[]

const realCreate = URL.createObjectURL
const realRevoke = URL.revokeObjectURL
let made: Blob[] = []
let givenBack: string[] = []
beforeEach(() => {
  made = []
  givenBack = []
  URL.createObjectURL = (blob: Blob) => `blob:test/${made.push(blob)}`
  URL.revokeObjectURL = (address: string) => void givenBack.push(address)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  URL.createObjectURL = realCreate
  URL.revokeObjectURL = realRevoke
})

function show(loader: IconLoader | null, icons: ReactNode) {
  return render(<IconSource.Provider value={loader}>{icons}</IconSource.Provider>)
}

describe('AppIcon', () => {
  it('shows the letter tile at once and the picture when the call has answered', async () => {
    const call = pending<Blob | null>()
    const loader = vi.fn<IconLoader>(() => call.promise)
    const { container } = show(loader, <AppIcon app={key('com.example.lumavane.notes')} name="lumavane Notes" size="row" />)
    const [tile] = tiles(container)
    expect(tile!.dataset.letter).toBe('L')
    expect(tile!.getAttribute('aria-hidden')).toBe('true')
    expect(tile!.className).toBe('app-icon app-icon-none')
    // The letter is drawn by the style sheet. It is no text of the row.
    expect(container.textContent).toBe('')
    expect(loader.mock.calls).toEqual([[key('com.example.lumavane.notes')]])

    await act(async () => call.resolve(picture()))
    const [image] = pictures(container)
    expect(image!.getAttribute('src')).toBe('blob:test/1')
    expect(image!.getAttribute('alt')).toBe('')
    expect(image!.className).toBe('app-icon')
    expect(tiles(container)).toEqual([])
    expect(made).toHaveLength(1)
  })

  it('has one box per size, the same for the tile and the picture', async () => {
    const loader: IconLoader = async (app) => (app.id === 'with' ? picture() : null)
    const { container } = show(
      loader,
      <>
        <AppIcon app={key('with')} name="A" size="panel" />
        <AppIcon app={key('with')} name="A" size="result" />
        <AppIcon app={key('without')} name="b" size="panel" />
        <AppIcon app={key('without')} name="b" size="result" />
      </>,
    )
    await waitFor(() => expect(pictures(container)).toHaveLength(2))
    expect(pictures(container).map((image) => image.className)).toEqual(['app-icon app-icon-panel', 'app-icon app-icon-result'])
    expect(tiles(container).map((tile) => tile.className)).toEqual([
      'app-icon app-icon-panel app-icon-none',
      'app-icon app-icon-result app-icon-none',
    ])
  })

  it('keeps the tile and says nothing when the call is refused', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const loader = vi.fn<IconLoader>(() => Promise.reject(internalError))
    const { container } = show(loader, <AppIcon app={key('a')} name="Quillmoor" size="row" />)
    await waitFor(() => expect(loader).toHaveBeenCalledTimes(1))
    await act(async () => {})
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['Q'])
    expect(pictures(container)).toEqual([])
    expect(error).not.toHaveBeenCalled()
    expect(warn).not.toHaveBeenCalled()
  })

  it('keeps the tile when the web view can make no address for the picture', async () => {
    URL.createObjectURL = () => {
      throw new TypeError('not here')
    }
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const { container } = show(async () => picture(), <AppIcon app={key('a')} name="Tidewick" size="row" />)
    await act(async () => {})
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['T'])
    expect(error).not.toHaveBeenCalled()
  })

  it('asks once for two icons of one application, and again for another source or scope', async () => {
    const loader = vi.fn<IconLoader>(async () => picture())
    const { container } = show(
      loader,
      <>
        <AppIcon app={key('a')} name="A" size="row" />
        <AppIcon app={key('a')} name="A" size="panel" />
        <AppIcon app={{ ...key('a'), scope: 'machine' }} name="A" size="row" />
        <AppIcon app={{ ...key('a'), source: 'homebrew' }} name="A" size="row" />
      </>,
    )
    await waitFor(() => expect(pictures(container)).toHaveLength(4))
    expect(loader).toHaveBeenCalledTimes(3)
    expect(pictures(container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/1', 'blob:test/1', 'blob:test/2', 'blob:test/3'])

    // An icon that is shown later takes the picture that is kept: no call, and no tile in between.
    cleanup()
    const again = show(loader, <AppIcon app={key('a')} name="A" size="result" />)
    expect(pictures(again.container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/1'])
    expect(loader).toHaveBeenCalledTimes(3)
  })

  it('never has more than four calls open, and still asks for every icon', async () => {
    const open: ReturnType<typeof pending<Blob | null>>[] = []
    let most = 0
    let running = 0
    const loader = vi.fn<IconLoader>(() => {
      const call = pending<Blob | null>()
      open.push(call)
      running += 1
      most = Math.max(most, running)
      return call.promise.finally(() => (running -= 1))
    })
    const ids = Array.from({ length: 10 }, (_, index) => `app-${index}`)
    const { container } = show(
      loader,
      ids.map((id) => <AppIcon key={id} app={key(id)} name={id} size="row" />),
    )
    expect(MAX_AT_ONCE).toBe(4)
    expect(loader).toHaveBeenCalledTimes(4)
    // In the order of the list.
    expect(loader.mock.calls.map(([app]) => app.id)).toEqual(ids.slice(0, 4))
    for (let next = 0; next < 10; next += 1) {
      // One is refused on the way: it frees its place like any other.
      await act(async () => (next === 2 ? open[next]!.reject(internalError) : open[next]!.resolve(picture())))
      await waitFor(() => expect(loader).toHaveBeenCalledTimes(Math.min(10, next + 5)))
      expect(running).toBeLessThanOrEqual(4)
    }
    expect(most).toBe(4)
    await waitFor(() => expect(pictures(container)).toHaveLength(9))
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['A'])
  })

  it('asks nothing without an application, and shows the letter of the name or a question mark', () => {
    const loader = vi.fn<IconLoader>(async () => picture())
    const { container } = show(
      loader,
      <>
        <AppIcon app={null} name="oldfield Scanner" size="row" />
        <AppIcon app={null} name={null} size="row" />
        <AppIcon app={null} name="   " size="row" />
        <AppIcon app={null} name="élan" size="row" />
      </>,
    )
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['O', '?', '?', 'É'])
    expect(loader).not.toHaveBeenCalled()
  })

  it('shows the tile without a source of icons', () => {
    const { container } = render(<AppIcon app={key('a')} name="Notes" size="row" />)
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['N'])
  })

  it('falls back to the tile when the picture cannot be drawn', async () => {
    const { container } = show(async () => picture(), <AppIcon app={key('a')} name="Brightmere" size="result" />)
    await waitFor(() => expect(pictures(container)).toHaveLength(1))
    fireEvent.error(pictures(container)[0]!)
    expect(pictures(container)).toEqual([])
    expect(tiles(container).map((tile) => [tile.dataset.letter, tile.className])).toEqual([['B', 'app-icon app-icon-result app-icon-none']])
  })

  it('follows the application it is given', async () => {
    const loader = vi.fn<IconLoader>(async (app) => (app.id === 'none' ? null : picture()))
    const view = show(loader, <AppIcon app={key('one')} name="One" size="panel" />)
    await waitFor(() => expect(pictures(view.container)).toHaveLength(1))
    view.rerender(
      <IconSource.Provider value={loader}>
        <AppIcon app={key('none')} name="Zero" size="panel" />
      </IconSource.Provider>,
    )
    // Never the picture of the application before.
    expect(pictures(view.container)).toEqual([])
    expect(tiles(view.container).map((tile) => tile.dataset.letter)).toEqual(['Z'])
    await act(async () => {})
    expect(pictures(view.container)).toEqual([])
    view.rerender(
      <IconSource.Provider value={loader}>
        <AppIcon app={key('one')} name="One" size="panel" />
      </IconSource.Provider>,
    )
    expect(pictures(view.container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/1'])
    expect(loader).toHaveBeenCalledTimes(2)
  })

  it('asks again for the icons that were missing when the list was read anew, and keeps the pictures', async () => {
    let installed = false
    const loader = vi.fn<IconLoader>(async (app) => (app.id === 'has' || installed ? picture() : null))
    const { container } = show(
      loader,
      <>
        <AppIcon app={key('has')} name="Has" size="row" />
        <AppIcon app={key('late')} name="Late" size="row" />
      </>,
    )
    await waitFor(() => expect(pictures(container)).toHaveLength(1))
    await act(async () => {})
    expect(loader).toHaveBeenCalledTimes(2)
    installed = true
    act(() => forgetMissingIcons())
    await waitFor(() => expect(pictures(container)).toHaveLength(2))
    expect(loader.mock.calls.map(([app]) => app.id)).toEqual(['has', 'late', 'late'])
    // Nothing was missing: nothing is asked.
    act(() => forgetMissingIcons())
    await act(async () => {})
    expect(loader).toHaveBeenCalledTimes(3)
  })

  // The clock of these tests is a fake one that only the test moves: no real time passes, so nothing
  // here depends on the speed of the machine. `waitFor` polls with real timers and is not used.
  it('counts a call without an answer after ten seconds as no icon, and gives its place to the next', async () => {
    vi.useFakeTimers()
    expect(ANSWER_WITHIN_MS).toBe(10_000)
    const open: ReturnType<typeof pending<Blob | null>>[] = []
    const loader = vi.fn<IconLoader>(() => {
      const call = pending<Blob | null>()
      open.push(call)
      return call.promise
    })
    const ids = ['hang-0', 'hang-1', 'hang-2', 'hang-3', 'next-4', 'next-5']
    const { container } = show(
      loader,
      ids.map((id) => <AppIcon key={id} app={key(id)} name={id} size="row" />),
    )
    // Four calls hang, as reads from a dead network path do. The other two wait for a place.
    expect(loader).toHaveBeenCalledTimes(4)
    await act(async () => void (await vi.advanceTimersByTimeAsync(ANSWER_WITHIN_MS - 1)))
    expect(loader).toHaveBeenCalledTimes(4)
    await act(async () => void (await vi.advanceTimersByTimeAsync(1)))
    // All four gave up their places. The two that waited are asked.
    expect(loader.mock.calls.map(([app]) => app.id)).toEqual(ids)
    await act(async () => {
      open[4]!.resolve(picture())
      open[5]!.resolve(null)
    })
    expect(pictures(container)).toHaveLength(1)
    expect(tiles(container).map((tile) => tile.dataset.letter)).toEqual(['H', 'H', 'H', 'H', 'N'])

    // An answer that comes too late is not used, and one that is refused too late says nothing.
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    await act(async () => {
      open[0]!.resolve(picture())
      open[1]!.reject(internalError)
    })
    expect(pictures(container)).toHaveLength(1)
    expect(made).toHaveLength(1)
    expect(error).not.toHaveBeenCalled()
    // A call that answered in time left no clock running: nothing changes later.
    await act(async () => void (await vi.advanceTimersByTimeAsync(10 * ANSWER_WITHIN_MS)))
    expect(loader).toHaveBeenCalledTimes(6)
    expect(pictures(container)).toHaveLength(1)

    // "No icon" by the clock is forgotten like any other when the list is read anew.
    act(() => forgetMissingIcons())
    expect(loader).toHaveBeenCalledTimes(10)
    expect(loader.mock.calls.slice(6).map(([app]) => app.id)).toEqual(['hang-0', 'hang-1', 'hang-2', 'hang-3'])
  })

  it('asks again for the listed pictures when the list was read anew, and shows the old one until the new one is there', async () => {
    const open = new Map<string, ReturnType<typeof pending<Blob | null>>[]>()
    const loader = vi.fn<IconLoader>((app) => {
      const call = pending<Blob | null>()
      open.set(app.id, [...(open.get(app.id) ?? []), call])
      return call.promise
    })
    const ids = ['replaced', 'lost', 'same', 'removed', 'slow']
    const { container } = show(
      loader,
      ids.map((id) => <AppIcon key={id} app={key(id)} name={id} size="row" />),
    )
    // Four are asked at once, the fifth when the first has answered.
    await act(async () => ids.slice(0, 4).forEach((id) => open.get(id)![0]!.resolve(picture())))
    const sources = () => [...container.querySelectorAll('.app-icon')].map((icon) => icon.getAttribute('src') ?? `tile ${(icon as HTMLElement).dataset.letter}`)
    expect(sources()).toEqual(['blob:test/1', 'blob:test/2', 'blob:test/3', 'blob:test/4', 'tile S'])
    expect(loader).toHaveBeenCalledTimes(5)

    // The list is read anew. "removed" is no longer in it, "slow" has not answered its first call yet.
    const listed = ['replaced', 'lost', 'same', 'slow'].map(key)
    act(() => refreshIcons(listed))
    expect(loader.mock.calls.slice(5).map(([app]) => app.id)).toEqual(['replaced', 'lost', 'same'])
    // Nothing changes on the page while the answers are on their way: no tile in between.
    expect(sources()).toEqual(['blob:test/1', 'blob:test/2', 'blob:test/3', 'blob:test/4', 'tile S'])
    // Read anew once more meanwhile: no second call for one that is still asked.
    act(() => refreshIcons(listed))
    expect(loader).toHaveBeenCalledTimes(8)
    expect(givenBack).toEqual([])

    // The replaced application has a new picture. The lost one has none any more.
    await act(async () => {
      open.get('replaced')![1]!.resolve(picture())
      open.get('lost')![1]!.resolve(null)
    })
    expect(sources()).toEqual(['blob:test/5', 'tile L', 'blob:test/3', 'blob:test/4', 'tile S'])
    // Only an address that a newer picture replaced, or that "no icon" replaced, is given back.
    expect(givenBack).toEqual(['blob:test/1', 'blob:test/2'])
    // A call that is refused is no answer: the picture stays.
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    await act(async () => open.get('same')![1]!.reject(internalError))
    expect(sources()).toEqual(['blob:test/5', 'tile L', 'blob:test/3', 'blob:test/4', 'tile S'])
    expect(error).not.toHaveBeenCalled()
    expect(givenBack).toHaveLength(2)

    // The first answer of the slow one is used as ever.
    await act(async () => open.get('slow')![0]!.resolve(picture()))
    expect(sources()).toEqual(['blob:test/5', 'tile L', 'blob:test/3', 'blob:test/4', 'blob:test/6'])

    // The next reading of the list: the lost one is asked as a missing icon, the others in the background.
    act(() => refreshIcons(listed))
    expect(
      loader.mock.calls
        .slice(8)
        .map(([app]) => app.id)
        .sort(),
    ).toEqual(['lost', 'replaced', 'same', 'slow'])
    // The removed application was never asked again and keeps its picture.
    expect(open.get('removed')).toHaveLength(1)
    expect(sources()[3]).toBe('blob:test/4')

    // An icon that is shown only now takes the newest picture at once.
    const later = show(loader, <AppIcon app={key('replaced')} name="replaced" size="panel" />)
    expect(pictures(later.container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/5'])
  })

  it('keeps the picture when the new call has not answered after ten seconds', async () => {
    vi.useFakeTimers()
    let hang = false
    const loader = vi.fn<IconLoader>(() => (hang ? new Promise<Blob | null>(() => {}) : Promise.resolve(picture())))
    const { container } = show(loader, <AppIcon app={key('a')} name="A" size="row" />)
    await act(async () => {})
    expect(pictures(container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/1'])
    hang = true
    act(() => refreshIcons([key('a')]))
    expect(loader).toHaveBeenCalledTimes(2)
    await act(async () => void (await vi.advanceTimersByTimeAsync(ANSWER_WITHIN_MS)))
    expect(pictures(container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/1'])
    expect(givenBack).toEqual([])
    // Its place is free again: the next reading of the list asks once more.
    hang = false
    act(() => refreshIcons([key('a')]))
    expect(loader).toHaveBeenCalledTimes(3)
    await act(async () => {})
    expect(pictures(container).map((image) => image.getAttribute('src'))).toEqual(['blob:test/2'])
    expect(givenBack).toEqual(['blob:test/1'])
  })
})

describe('the icons on the screens', () => {
  it('asks for the icon of every row once, shows it in the list and the panel, and reads the names as before', async () => {
    const notes = fixtures.apps.apps[0]!
    const { ipc, container } = renderApp({ listApps: fixtures.apps }, (fake) =>
      fake.appIcon.mockImplementation(async (app) => (app.id === notes.key.id ? picture() : null)),
    )
    await screen.findByRole('table', { name: 'Installed applications' })
    await waitFor(() => expect(pictures(container)).toHaveLength(1))
    expect(ipc.appIcon.mock.calls.map(([app]) => app.id).sort()).toEqual(fixtures.apps.apps.map((app) => app.key.id).sort())
    const rows = [...container.querySelectorAll('tbody tr')]
    // By name: Fennick Terminal, Ironbriar Shield, Lumavane Notes.
    expect(rows.map((row) => row.querySelector('th .app-icon')!.tagName)).toEqual(['SPAN', 'SPAN', 'IMG'])
    expect(rows.map((row) => (row.querySelector('th .app-icon') as HTMLElement).dataset.letter)).toEqual(['F', 'I', undefined])
    // The icon stands before the name, inside the cell that names the row.
    expect(rows[2]!.querySelector('th')!.textContent).toBe('Lumavane NotesLumavane Labs')

    fireEvent.click(screen.getByText('Lumavane Notes'))
    const panel = container.querySelector('.panel')!
    expect(panel.querySelector('img.app-icon-panel')!.getAttribute('src')).toBe(pictures(container)[0]!.getAttribute('src'))
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('Lumavane Notes')
    // The list was read once here, so the picture was asked for once. What a second reading asks is tested above.
    expect(ipc.appIcon.mock.calls.filter(([app]) => app.id === notes.key.id)).toHaveLength(1)
  })

  it('shows no icon for a job of History that names no application', async () => {
    const { container } = renderApp({ listHistory: fixtures.history })
    fireEvent.click(screen.getByRole('button', { name: 'History' }))
    await screen.findByRole('table', { name: 'What SpiderCleaner did' })
    const rows = [...container.querySelectorAll('tbody tr')]
    const withApp = fixtures.history.jobs.filter((job) => job.app !== null).length
    expect(withApp).toBeGreaterThan(0)
    expect(withApp).toBeLessThan(fixtures.history.jobs.length)
    expect(container.querySelectorAll('tbody .app-icon')).toHaveLength(withApp)
    expect(rows.filter((row) => row.querySelector('.muted') && row.querySelector('.app-icon'))).toEqual([])
  })
})
