/**
 * The size of an application (`src/AppSize.tsx`) in the list and in the details, and "Data it keeps" in the
 * details (`src/screens/Applications.tsx`): what is shown for every answer, how often Rust is asked, and that
 * nothing of it can be chosen.
 */
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ANSWER_WITHIN_MS, AppSizeCell, AppSizeFact, MAX_AT_ONCE, refreshSizes, SizeSource, sizeText, type SizeLoader } from '../src/AppSize'
import { formatBytes } from '../src/format'
import type { AppDataView, AppKey, AppSizeView } from '../src/ipc'
import { t } from '../src/text'
import { aPath, internalError, pending, renderApp, type FakeIpc } from './helpers'
import { fixtures } from './fixtures'

const key = (id: string): AppKey => ({ source: 'app-bundle', scope: 'current-user', id })
const size = (bytes: number | null, complete = true): AppSizeView => ({ bytes, complete })

/** Every reading of the list answers with a list of its own, as Rust does: the window tells a new list by that. */
const readAnew = (fake: FakeIpc) => void fake.listApps.mockImplementation(async () => structuredClone(fixtures.apps))

afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

function show(loader: SizeLoader | null, sizes: ReactNode) {
  return render(<SizeSource.Provider value={loader}>{sizes}</SizeSource.Provider>)
}

/** One box per application, so each size can be read by itself. */
const cells = (ids: string[]) =>
  ids.map((id) => (
    <p key={id} data-id={id}>
      <AppSizeCell app={key(id)} />
    </p>
  ))
const texts = (container: HTMLElement) => [...container.querySelectorAll('p[data-id]')].map((box) => box.textContent)

describe('the size of an application', () => {
  it('shows nothing until the call has answered, then the size in the words of the Leftovers page', async () => {
    const call = pending<AppSizeView>()
    const loader = vi.fn<SizeLoader>(() => call.promise)
    const { container } = show(
      loader,
      <>
        {cells(['a'])}
        <dd>
          <AppSizeFact app={key('a')} />
        </dd>
      </>,
    )
    // No word, no dash, no spinner while it is asked.
    expect(container.textContent).toBe('')
    expect(container.querySelector('[aria-busy], [role="status"], .size-none')).toBeNull()
    expect(loader.mock.calls).toEqual([[key('a')]])

    await act(async () => call.resolve(fixtures.size.measured))
    const words = formatBytes(fixtures.size.measured.bytes!)
    expect(words).toBe('148.3 MB')
    expect(texts(container)).toEqual([words])
    expect(container.querySelector('dd')!.textContent).toBe(words)
  })

  it('says "more than" for a size that could not be read to the end, on a small line above the number', async () => {
    const { container } = show(async () => fixtures.size.incomplete, <>{cells(['a'])}<dd><AppSizeFact app={key('a')} /></dd></>)
    await act(async () => {})
    expect(texts(container)).toEqual(['more than 9 PB'])
    expect(texts(container)[0]).toBe(t.size.moreThan(formatBytes(fixtures.size.incomplete.bytes!)))
    const box = container.querySelector('p[data-id]')!
    expect(box.querySelector('.cell-sub')!.textContent).toBe(t.size.moreThanLead)
    expect(box.querySelector('.size-bound')!.textContent).toBe('9 PB')
    expect(container.querySelector('dd')!.textContent).toBe('more than 9 PB')
    expect(t.size.moreThan('x')).toBe(`${t.size.moreThanLead} x`)
  })

  it('shows a dash that a screen reader reads as "Not known", and never a zero', async () => {
    const { container } = show(async () => fixtures.size.notKnown, <>{cells(['a'])}<dd><AppSizeFact app={key('a')} /></dd></>)
    await act(async () => {})
    const box = container.querySelector('p[data-id]')!
    const dash = box.querySelector('.size-none')!
    // The dash is drawn by the style sheet and hidden from a screen reader. The words stand beside it.
    expect(dash.getAttribute('aria-hidden')).toBe('true')
    expect(dash.textContent).toBe('')
    expect(box.querySelector('.visually-hidden')!.textContent).toBe('Not known')
    expect(box.textContent).toBe('Not known')
    expect(box.querySelector('[title]')).toBeNull()
    // The details have room for the words.
    expect(container.querySelector('dd')!.textContent).toBe('Not known')
    expect(container.querySelector('dd .size-none')).toBeNull()
    expect(container.textContent).not.toMatch(/\d/)
  })

  it('takes a refused call and an answer that is no size as "not known", and says nothing', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const answers: Record<string, unknown> = {
      empty: undefined,
      nothing: null,
      negative: { bytes: -1, complete: true },
      text: { bytes: '5', complete: true },
      endless: { bytes: Number.POSITIVE_INFINITY, complete: true },
      none: { bytes: Number.NaN, complete: false },
    }
    const loader = vi.fn<SizeLoader>((app) =>
      {
      if (app.id === 'thrown') throw new Error('no bridge')
      return app.id === 'refused' ? Promise.reject(internalError) : Promise.resolve(answers[app.id] as AppSizeView)
    })
    const ids = ['refused', 'thrown', ...Object.keys(answers)]
    const { container } = show(loader, cells(ids))
    await waitFor(() => expect(loader).toHaveBeenCalledTimes(ids.length))
    await act(async () => {})
    expect(texts(container)).toEqual(ids.map(() => 'Not known'))
    expect(error).not.toHaveBeenCalled()
    expect(warn).not.toHaveBeenCalled()
    // A size of zero that Rust names is a size.
    expect(sizeText(size(0))).toBe('0 bytes')
    expect(sizeText(size(null))).toBeNull()
  })

  it('asks once for one application, wherever its size is shown, and again for another source or scope', async () => {
    const loader = vi.fn<SizeLoader>(async (app) => size(app.scope === 'machine' ? 2_000_000 : app.source === 'homebrew' ? 3_000_000 : 1_000_000))
    const { container } = show(
      loader,
      <>
        <p><AppSizeCell app={key('a')} /></p>
        <p><AppSizeFact app={key('a')} /></p>
        <p><AppSizeCell app={{ ...key('a'), scope: 'machine' }} /></p>
        <p><AppSizeCell app={{ ...key('a'), source: 'homebrew' }} /></p>
      </>,
    )
    await act(async () => {})
    expect([...container.querySelectorAll('p')].map((box) => box.textContent)).toEqual(['1 MB', '1 MB', '2 MB', '3 MB'])
    expect(loader).toHaveBeenCalledTimes(3)

    // A size that is shown later takes what is kept: no call, and nothing empty in between.
    cleanup()
    const again = show(loader, <p><AppSizeFact app={key('a')} /></p>)
    expect(again.container.textContent).toBe('1 MB')
    expect(loader).toHaveBeenCalledTimes(3)
  })

  it('never has more than four calls open, and still asks for every size', async () => {
    const open: ReturnType<typeof pending<AppSizeView>>[] = []
    let most = 0
    let running = 0
    const loader = vi.fn<SizeLoader>(() => {
      const call = pending<AppSizeView>()
      open.push(call)
      running += 1
      most = Math.max(most, running)
      return call.promise.finally(() => (running -= 1))
    })
    const ids = Array.from({ length: 10 }, (_, index) => `app-${index}`)
    const { container } = show(loader, cells(ids))
    expect(MAX_AT_ONCE).toBe(4)
    expect(loader).toHaveBeenCalledTimes(4)
    expect(loader.mock.calls.map(([app]) => app.id)).toEqual(ids.slice(0, 4))
    for (let next = 0; next < 10; next += 1) {
      // One is refused on the way: it frees its place like any other.
      await act(async () => (next === 2 ? open[next]!.reject(internalError) : open[next]!.resolve(size((next + 1) * 1_000_000))))
      await waitFor(() => expect(loader).toHaveBeenCalledTimes(Math.min(10, next + 5)))
      expect(running).toBeLessThanOrEqual(4)
    }
    expect(most).toBe(4)
    await waitFor(() => expect(texts(container).filter((text) => text !== '')).toHaveLength(10))
    expect(texts(container)).toEqual(['1 MB', '2 MB', 'Not known', '4 MB', '5 MB', '6 MB', '7 MB', '8 MB', '9 MB', '10 MB'])
  })

  it('asks the listed applications again when the list was read anew, and keeps each number until its new answer', async () => {
    const open = new Map<string, ReturnType<typeof pending<AppSizeView>>[]>()
    const loader = vi.fn<SizeLoader>((app) => {
      const call = pending<AppSizeView>()
      open.set(app.id, [...(open.get(app.id) ?? []), call])
      return call.promise
    })
    const ids = ['grown', 'unknown', 'removed', 'slow']
    const { container } = show(loader, cells(ids))
    await act(async () => {
      open.get('grown')![0]!.resolve(size(1_000_000))
      open.get('unknown')![0]!.resolve(size(null))
      open.get('removed')![0]!.resolve(size(3_000_000))
    })
    expect(texts(container)).toEqual(['1 MB', 'Not known', '3 MB', ''])

    // The list was read again without the removed one. The slow one is still being asked.
    const listed = ['grown', 'unknown', 'slow', 'never-shown'].map(key)
    act(() => refreshSizes(listed))
    expect(loader.mock.calls.slice(4).map(([app]) => app.id)).toEqual(['grown', 'unknown'])
    // Nothing changes on the page while the answers are on their way.
    expect(texts(container)).toEqual(['1 MB', 'Not known', '3 MB', ''])
    // Read anew once more meanwhile: no second call for one that is still asked.
    act(() => refreshSizes(listed))
    expect(loader).toHaveBeenCalledTimes(6)

    await act(async () => {
      open.get('grown')![1]!.resolve(size(2_500_000, false))
      open.get('unknown')![1]!.resolve(size(4_000_000))
    })
    expect(texts(container)).toEqual(['more than 2.5 MB', '4 MB', '3 MB', ''])
    await act(async () => open.get('slow')![0]!.resolve(size(5_000_000)))
    expect(texts(container)).toEqual(['more than 2.5 MB', '4 MB', '3 MB', '5 MB'])

    // A new call that is refused is "not known": Rust has forgotten the old number too.
    act(() => refreshSizes(listed))
    expect(loader).toHaveBeenCalledTimes(9)
    await act(async () => open.get('grown')![2]!.reject(internalError))
    expect(texts(container)).toEqual(['Not known', '4 MB', '3 MB', '5 MB'])
    // The removed application was never asked again.
    expect(open.get('removed')).toHaveLength(1)
    expect(open.has('never-shown')).toBe(false)
  })

  it('gives the place of a call that has not answered after ten seconds to the next one, and still takes a late answer', async () => {
    vi.useFakeTimers()
    const slow = pending<AppSizeView>()
    const loader = vi.fn<SizeLoader>((app) => (app.id.startsWith('slow') ? (app.id === 'slow-0' ? slow.promise : new Promise<AppSizeView>(() => {})) : Promise.resolve(size(1_000_000))))
    const ids = ['slow-0', 'slow-1', 'slow-2', 'slow-3', 'quick']
    const { container } = show(loader, cells(ids))
    await act(async () => {})
    // Four calls hang and hold every place.
    expect(loader).toHaveBeenCalledTimes(4)
    expect(texts(container)).toEqual(['', '', '', '', ''])
    await act(async () => void (await vi.advanceTimersByTimeAsync(ANSWER_WITHIN_MS)))
    expect(loader).toHaveBeenCalledTimes(5)
    expect(texts(container)).toEqual(['Not known', 'Not known', 'Not known', 'Not known', '1 MB'])
    // While its call is open an application is not asked a second time: Rust would answer "not known" at once.
    act(() => refreshSizes(ids.map(key)))
    expect(loader.mock.calls.map(([app]) => app.id)).toEqual([...ids, 'quick'])
    // A size that arrives late is still its size.
    await act(async () => slow.resolve(size(7_000_000)))
    expect(texts(container)[0]).toBe('7 MB')
  })

  it('shows nothing without a source of sizes', () => {
    const { container } = render(<p><AppSizeCell app={key('a')} /></p>)
    expect(container.textContent).toBe('')
  })
})

describe('the sizes on the Applications screen', () => {
  const apps = fixtures.apps.apps
  const rowOf = (container: HTMLElement, name: string) =>
    [...container.querySelectorAll('tbody tr')].find((row) => row.querySelector('.cell-title')?.textContent === name)!
  const factOf = (panel: Element, label: string) =>
    [...panel.querySelectorAll('.facts dt')].find((term) => term.textContent === label)?.nextElementSibling ?? null
  const bySize = (answers: Record<string, AppSizeView>) => async (app: AppKey) => answers[app.id] ?? fixtures.size.notKnown

  it('has a Size column between Source and Status, asks once for every row, and never makes the list wait', async () => {
    const slow = pending<AppSizeView>()
    const { ipc, container } = renderApp({ listApps: fixtures.apps }, (fake) => fake.appSize.mockReturnValue(slow.promise))
    const table = await screen.findByRole('table', { name: 'Installed applications' })
    expect([...table.querySelectorAll('thead th')].map((head) => head.textContent)).toEqual(['Name', 'Version', 'Source', 'Size', 'Status'])
    expect(table.querySelector('thead th.col-size.col-size-app')!.textContent).toBe('Size')
    // The list is there, with every row, while no size has answered.
    expect(container.querySelectorAll('tbody tr')).toHaveLength(apps.length)
    expect([...container.querySelectorAll('tbody td.col-size')].map((cell) => cell.textContent)).toEqual(apps.map(() => ''))
    await waitFor(() => expect(ipc.appSize).toHaveBeenCalledTimes(apps.length))
    expect(ipc.appSize.mock.calls.map(([app]) => app.id).sort()).toEqual(apps.map((app) => app.key.id).sort())
    // The cell stands between the source and the status of its row.
    const cellsOf = [...rowOf(container, 'Lumavane Notes').children].map((cell) => cell.className)
    expect(cellsOf.slice(1)).toEqual(['col-version num', 'col-source', 'col-size col-size-app num', 'col-status'])

    await act(async () => slow.resolve(fixtures.size.measured))
    expect([...container.querySelectorAll('tbody td.col-size')].map((cell) => cell.textContent)).toEqual(apps.map(() => '148.3 MB'))
    // No data of any application was asked for: the list never measures what the applications keep.
    expect(ipc.appData).not.toHaveBeenCalled()
  })

  it('shows each size as it is: a number, "more than", or the dash', async () => {
    const answers = { 'com.example.lumavane.notes': fixtures.size.measured, 'fennick-terminal': fixtures.size.incomplete }
    const { ipc, container } = renderApp({ listApps: fixtures.apps }, (fake) => fake.appSize.mockImplementation(bySize(answers)))
    await screen.findByRole('table', { name: 'Installed applications' })
    await waitFor(() => expect(rowOf(container, 'Lumavane Notes').querySelector('.col-size')!.textContent).toBe('148.3 MB'))
    expect(rowOf(container, 'Fennick Terminal').querySelector('.col-size')!.textContent).toBe('more than 9 PB')
    const unknown = rowOf(container, 'Ironbriar Shield').querySelector('.col-size')!
    expect(unknown.textContent).toBe('Not known')
    expect(unknown.querySelector('.size-none[aria-hidden="true"]')).not.toBeNull()

    // The details name the size too, after the other facts, from the same call.
    fireEvent.click(screen.getByText('Fennick Terminal'))
    const panel = container.querySelector('.panel')!
    expect(factOf(panel, 'Size')!.textContent).toBe('more than 9 PB')
    const facts = [...panel.querySelectorAll('.facts dt')].map((term) => term.textContent)
    expect(facts.indexOf('Size')).toBeGreaterThan(facts.indexOf('Source'))
    fireEvent.click(screen.getByText('Ironbriar Shield'))
    expect(factOf(container.querySelector('.panel')!, 'Size')!.textContent).toBe('Not known')
    expect(ipc.appSize).toHaveBeenCalledTimes(apps.length)
  })

  it('asks for the sizes again when the list was read anew, and keeps the old number meanwhile', async () => {
    const { ipc, container } = renderApp({ appSize: fixtures.size.measured }, readAnew)
    await screen.findByRole('table', { name: 'Installed applications' })
    await waitFor(() => expect(rowOf(container, 'Lumavane Notes').querySelector('.col-size')!.textContent).toBe('148.3 MB'))
    expect(ipc.appSize).toHaveBeenCalledTimes(apps.length)
    const next = pending<AppSizeView>()
    ipc.appSize.mockReturnValue(next.promise)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(ipc.appSize).toHaveBeenCalledTimes(apps.length * 2))
    expect(rowOf(container, 'Lumavane Notes').querySelector('.col-size')!.textContent).toBe('148.3 MB')
    await act(async () => next.resolve({ bytes: 2_000_000, complete: true }))
    expect(rowOf(container, 'Lumavane Notes').querySelector('.col-size')!.textContent).toBe('2 MB')
  })
})

describe('"Data it keeps" in the details', () => {
  const apps = fixtures.apps.apps
  const notes = apps.find((app) => app.name === 'Lumavane Notes')!
  const factOf = (panel: Element, label: string) =>
    [...panel.querySelectorAll('.facts dt')].find((term) => term.textContent === label)?.nextElementSibling ?? null
  const NOTE = 'Information only. What is left after the uninstall is shown under Leftovers.'
  const NONE = 'No data folder with this application\u2019s identifier was found.'
  /** Everything the panel says about what the application keeps. */
  const said = (container: HTMLElement) => {
    const panel = container.querySelector('.panel')!
    return {
      fact: factOf(panel, 'Data it keeps')?.textContent ?? null,
      places: [...panel.querySelectorAll('.keeps-places li')].map((row) => [row.querySelector('.path')!.textContent, row.querySelector('.keeps-size')!.textContent]),
      note: [...panel.querySelectorAll('.note')].map((note) => note.textContent).filter((text) => text === NOTE || text === NONE),
    }
  }
  const NOTHING = { fact: null, places: [], note: [] }

  async function open(answers: Parameters<typeof renderApp>[0], prepare?: Parameters<typeof renderApp>[1], name = 'Lumavane Notes') {
    const view = renderApp({ listApps: fixtures.apps, ...answers }, prepare)
    await screen.findByRole('table', { name: 'Installed applications' })
    fireEvent.click(screen.getByText(name))
    await screen.findByRole('heading', { level: 2, name })
    return view
  }

  it('names the sum and every place with its size, for the application whose panel is open, and offers nothing', async () => {
    const { ipc, container } = await open({ appData: fixtures.data.measured })
    await waitFor(() => expect(said(container).fact).not.toBeNull())
    expect(ipc.appData.mock.calls).toEqual([[notes.key]])
    // One place was not measured, so the sum is a lower bound.
    expect(fixtures.data.measured.complete).toBe(false)
    expect(said(container)).toEqual({
      fact: 'more than 61.8 kB in 2 places',
      places: [
        ['~/Library/Application Support/com.example.lumavane.notes', '61.8 kB'],
        ['~/Library/Caches/com.example.lumavane.notes', 'Not measured'],
      ],
      note: [NOTE],
    })
    expect(screen.getByText(aPath('~/Library/Caches/com.example.lumavane.notes'))).toBeTruthy()
    const panel = container.querySelector('.panel')!
    const list = within(panel as HTMLElement).getByRole('list', { name: 'What this application keeps, by place' })
    expect(list.querySelectorAll('li')).toHaveLength(2)

    // Information only: nothing in it can be pressed, ticked or followed.
    const block = panel.querySelector('.keeps')!
    const controls = 'button, input, select, textarea, a, [role="button"], [role="checkbox"], [role="link"], [tabindex], [onclick]'
    expect(block.querySelectorAll(controls)).toHaveLength(0)
    expect(factOf(panel, 'Data it keeps')!.parentElement!.querySelectorAll(controls)).toHaveLength(0)
    // It stands after the facts and before the button, and the only checkbox or button of the panel is not in it.
    const order = [...panel.children].map((child) => child.className)
    expect(order.indexOf('keeps')).toBe(order.indexOf('facts') + 1)
    expect(order.indexOf('keeps')).toBeLessThan(order.indexOf('panel-actions stay'))
    expect(order).toContain('panel-actions stay')
    expect(panel.querySelectorAll('input')).toHaveLength(0)
  })

  it('words one place and several, and a sum that is whole', async () => {
    const one: AppDataView = { state: 'measured', places: [fixtures.data.measured.places[0]!], totalBytes: 61824, complete: true }
    const { container } = await open({ appData: one })
    await waitFor(() => expect(said(container).fact).toBe('61.8 kB in 1 place'))
    expect(t.apps.detail.data.summary('1.5 GB', 3)).toBe('1.5 GB in 3 places')
  })

  it('says in one line that nothing was found when the application keeps nothing', async () => {
    const { container } = await open({ appData: fixtures.data.nothingKept })
    await waitFor(() => expect(said(container).note).toEqual([NONE]))
    expect(said(container)).toEqual({ fact: null, places: [], note: [NONE] })
    expect(container.querySelector('.keeps')).toBeNull()
  })

  it('says nothing at all for an application it cannot speak about, while a job runs, and for one that is gone', async () => {
    for (const answer of [fixtures.data.unsupported, fixtures.data.busy, fixtures.data.gone]) {
      const { ipc, container } = await open({ appData: answer })
      await waitFor(() => expect(ipc.appData).toHaveBeenCalledTimes(1))
      await act(async () => {})
      expect(said(container), answer.state).toEqual(NOTHING)
      expect(container.querySelector('.panel [aria-busy]'), answer.state).toBeNull()
      cleanup()
    }
  })

  it('says nothing while the answer is on its way and when the call is refused, and shows no error', async () => {
    const call = pending<AppDataView>()
    const { ipc, container } = await open({}, (fake) => fake.appData.mockReturnValue(call.promise))
    await waitFor(() => expect(ipc.appData).toHaveBeenCalledTimes(1))
    expect(said(container)).toEqual(NOTHING)
    expect(container.querySelector('.panel [aria-busy], .panel [role="status"]:not(.visually-hidden)')).toBeNull()
    // The button is there and usable meanwhile.
    expect((screen.getByRole('button', { name: 'Uninstall...' }) as HTMLButtonElement).disabled).toBe(false)
    await act(async () => call.reject(internalError))
    expect(said(container)).toEqual(NOTHING)
    expect(screen.queryByRole('alert')).toBeNull()
    expect(container.textContent).not.toContain(internalError.message)
  })

  it('drops a late answer for an application whose panel is not open any more', async () => {
    const calls = new Map<string, ReturnType<typeof pending<AppDataView>>>()
    const { container } = await open({}, (fake) =>
      fake.appData.mockImplementation((app) => {
        const call = pending<AppDataView>()
        calls.set(app.id, call)
        return call.promise
      }),
    )
    await waitFor(() => expect(calls.has(notes.key.id)).toBe(true))
    // Another application is opened before the first answer.
    fireEvent.click(screen.getByText('Fennick Terminal'))
    await waitFor(() => expect(calls.has('fennick-terminal')).toBe(true))
    await act(async () => calls.get(notes.key.id)!.resolve(fixtures.data.measured))
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('Fennick Terminal')
    expect(said(container)).toEqual(NOTHING)
    await act(async () => calls.get('fennick-terminal')!.resolve(fixtures.data.nothingKept))
    expect(said(container).note).toEqual([NONE])

    // And for a panel that was closed.
    fireEvent.click(screen.getByText('Lumavane Notes'))
    await waitFor(() => expect(said(container).note).toEqual([]))
    fireEvent.click(screen.getByRole('button', { name: 'Close details' }))
    expect(container.querySelector('.panel')).toBeNull()
    await act(async () => calls.get(notes.key.id)!.resolve(fixtures.data.measured))
    expect(container.querySelector('.panel')).toBeNull()
    expect(container.querySelector('.keeps')).toBeNull()
  })

  it('asks again when the list was read anew while the panel is open, and keeps the block in place meanwhile', async () => {
    const { ipc, container } = await open({ appData: fixtures.data.measured }, readAnew)
    await waitFor(() => expect(said(container).places).toHaveLength(2))
    const next = pending<AppDataView>()
    ipc.appData.mockReturnValue(next.promise)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(ipc.appData).toHaveBeenCalledTimes(2))
    expect(ipc.appData.mock.calls[1]).toEqual([notes.key])
    // The old block stays while the new answer is on its way: the button below it does not jump twice.
    expect(said(container).places).toHaveLength(2)
    const grown: AppDataView = { state: 'measured', places: [{ displayPath: '~/Library/Caches/com.example.lumavane.notes', bytes: 2_000_000, entries: 9 }], totalBytes: 2_000_000, complete: true }
    await act(async () => next.resolve(grown))
    expect(said(container)).toEqual({ fact: '2 MB in 1 place', places: [['~/Library/Caches/com.example.lumavane.notes', '2 MB']], note: [NOTE] })

    // "Busy" is no news about the folders: what is shown stays. "Gone" takes it away.
    ipc.appData.mockResolvedValue(fixtures.data.busy)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(ipc.appData).toHaveBeenCalledTimes(3))
    await act(async () => {})
    expect(said(container).fact).toBe('2 MB in 1 place')
    ipc.appData.mockResolvedValue(fixtures.data.gone)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(said(container)).toEqual(NOTHING))
    expect(ipc.appData).toHaveBeenCalledTimes(4)
  })

  it('asks once for each panel that is opened, and what one application keeps is never shown for another', async () => {
    const { ipc, container } = await open({}, (fake) =>
      fake.appData.mockImplementation(async (app) => (app.id === notes.key.id ? fixtures.data.measured : fixtures.data.unsupported)),
    )
    await waitFor(() => expect(said(container).places).toHaveLength(2))
    fireEvent.click(screen.getByText('Fennick Terminal'))
    // At once, before the answer for the other application.
    expect(said(container)).toEqual(NOTHING)
    await waitFor(() => expect(ipc.appData).toHaveBeenCalledTimes(2))
    await act(async () => {})
    expect(said(container)).toEqual(NOTHING)
    expect(ipc.appData.mock.calls.map(([app]) => app.id)).toEqual([notes.key.id, 'fennick-terminal'])
  })
})
