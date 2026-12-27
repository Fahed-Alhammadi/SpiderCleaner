/**
 * The order of the list of applications (`src/sortApps.ts`), the column heads and the Sort menu, the Show
 * filter and the install date in the details (`src/screens/Applications.tsx`).
 */
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { formatDate, formatDay, formatInstalled } from '../src/format'
import type { AppEntry, AppKey, AppSizeView, AppsView, InstalledWhen } from '../src/ipc'
import { DEFAULT_ORDER, SORT_ORDERS, afterClick, installedMs, orderId, orderOf, sortApps, type SortOrder } from '../src/sortApps'
import { t } from '../src/text'
import { fixtures } from './fixtures'
import { pending, renderApp, type FakeIpc } from './helpers'

afterEach(cleanup)

const day = (year: number, month: number, d: number): InstalledWhen => ({ kind: 'day', year, month, day: d })

function app(name: string, installed: InstalledWhen | null = null, blocked = false): AppEntry {
  return {
    key: { source: 'app-bundle', scope: 'current-user', id: `com.example.${name.toLowerCase()}` },
    name,
    version: '1.0',
    publisher: null,
    blockers: blocked ? ['system-component'] : [],
    installedFor: null,
    installed,
  }
}

// Four made-up applications. Sizes: Birch 300, Cedar "more than 200", Aspen 5, Dogwood not known.
// Days: Aspen 2026, Cedar 2025 (an instant), Birch 2024, Dogwood not known.
const ASPEN = app('Aspen', day(2026, 3, 12))
const BIRCH = app('Birch', day(2024, 5, 21), true)
const CEDAR = app('Cedar', { kind: 'at', ms: Date.UTC(2025, 7, 4, 12) })
const DOGWOOD = app('Dogwood', null, true)
const ALL = [CEDAR, ASPEN, DOGWOOD, BIRCH]
const SIZES: Record<string, AppSizeView> = {
  [ASPEN.key.id]: { bytes: 5_000_000, complete: true },
  [BIRCH.key.id]: { bytes: 300_000_000, complete: true },
  [CEDAR.key.id]: { bytes: 200_000_000, complete: false },
  [DOGWOOD.key.id]: { bytes: null, complete: true },
}
const sizeOf = (entry: AppEntry) => SIZES[entry.key.id]
const names = (list: AppEntry[]) => list.map((entry) => entry.name).join(' ')
const order = (key: SortOrder['key'], descending: boolean): SortOrder => ({ key, descending })

describe('the order of a list', () => {
  it('goes by name in both directions', () => {
    expect(names(sortApps(ALL, order('name', false), sizeOf))).toBe('Aspen Birch Cedar Dogwood')
    expect(names(sortApps(ALL, order('name', true), sizeOf))).toBe('Dogwood Cedar Birch Aspen')
    // The list that was given is left as it was.
    expect(names(ALL)).toBe('Cedar Aspen Dogwood Birch')
  })

  it('goes by size, with "more than" as its number and a size that is not known at the end both ways', () => {
    expect(names(sortApps(ALL, order('size', true), sizeOf))).toBe('Birch Cedar Aspen Dogwood')
    expect(names(sortApps(ALL, order('size', false), sizeOf))).toBe('Aspen Cedar Birch Dogwood')
  })

  it('puts a size that has not arrived yet at the end, beside one that is not known, by name', () => {
    const some = (entry: AppEntry) => (entry === BIRCH ? undefined : sizeOf(entry))
    expect(names(sortApps(ALL, order('size', true), some))).toBe('Cedar Aspen Birch Dogwood')
    expect(names(sortApps(ALL, order('size', false), some))).toBe('Aspen Cedar Birch Dogwood')
    expect(names(sortApps(ALL, order('size', true), () => undefined))).toBe('Aspen Birch Cedar Dogwood')
  })

  it('goes by the install date, a day and an instant alike, with no date at the end both ways', () => {
    expect(names(sortApps(ALL, order('installed', true), sizeOf))).toBe('Aspen Cedar Birch Dogwood')
    expect(names(sortApps(ALL, order('installed', false), sizeOf))).toBe('Birch Cedar Aspen Dogwood')
  })

  it('puts equal ones in the order of their names, whatever the direction', () => {
    const twins = [app('Zinnia', day(2026, 1, 1)), app('Yarrow', day(2026, 1, 1)), app('Xeranthemum', day(2020, 1, 1))]
    expect(names(sortApps(twins, order('installed', true), sizeOf))).toBe('Yarrow Zinnia Xeranthemum')
    expect(names(sortApps(twins, order('installed', false), sizeOf))).toBe('Xeranthemum Yarrow Zinnia')
    const same = () => ({ bytes: 7, complete: true })
    expect(names(sortApps(twins, order('size', true), same))).toBe('Xeranthemum Yarrow Zinnia')
  })

  it('reads a day as the start of that day here, an instant as it is, and anything else as not known', () => {
    expect(installedMs(day(2026, 3, 12))).toBe(new Date(2026, 2, 12).getTime())
    expect(installedMs({ kind: 'at', ms: 1_754_300_000_000 })).toBe(1_754_300_000_000)
    expect(installedMs(null)).toBeNull()
    expect(installedMs(undefined)).toBeNull()
    expect(installedMs({ kind: 'at', ms: Number.NaN })).toBeNull()
    expect(installedMs({ kind: 'later' } as unknown as InstalledWhen)).toBeNull()
    expect(formatInstalled(day(2026, 3, 12))).toBe(formatDay(2026, 3, 12))
    expect(formatInstalled({ kind: 'at', ms: 1_754_300_000_000 })).toBe(formatDate(1_754_300_000_000))
    expect(formatInstalled(null)).toBeNull()
    expect(formatInstalled({ kind: 'at', ms: Number.NaN })).toBeNull()
  })

  it('offers six orders, each with its words, and starts by name', () => {
    expect(SORT_ORDERS.map(orderId)).toEqual(['name-up', 'name-down', 'size-down', 'size-up', 'installed-down', 'installed-up'])
    for (const one of SORT_ORDERS) expect(t.apps.sort.order[orderId(one)], orderId(one)).toBeTruthy()
    expect(DEFAULT_ORDER).toEqual(order('name', false))
    expect(orderOf('size-up')).toEqual(order('size', false))
    expect(orderOf('nonsense')).toEqual(DEFAULT_ORDER)
  })

  it('sorts a column the usual way at the first click and turns it around at the next', () => {
    expect(afterClick(order('name', false), 'size')).toEqual(order('size', true))
    expect(afterClick(order('size', true), 'size')).toEqual(order('size', false))
    expect(afterClick(order('size', false), 'name')).toEqual(order('name', false))
    expect(afterClick(order('name', false), 'name')).toEqual(order('name', true))
  })
})

const view: AppsView = { ...fixtures.apps, apps: ALL }
const answerSizes = (ipc: FakeIpc) => void ipc.appSize.mockImplementation(async (key: AppKey) => SIZES[key.id]!)

async function list() {
  const table = await screen.findByRole('table', { name: t.apps.tableLabel })
  return {
    table,
    rows: () => within(table).getAllByRole('rowheader').map((cell) => /^(Aspen|Birch|Cedar|Dogwood|)/.exec(cell.textContent!)![1]).join(' '),
    head: (label: string) => within(table).getByRole('columnheader', { name: new RegExp(`^${label}`) }),
    sortMenu: () => document.querySelector<HTMLSelectElement>('select[data-sort]')!,
    showMenu: () => document.querySelector<HTMLSelectElement>('select[data-show]')!,
  }
}

describe('the list of applications', () => {
  it('starts by name and says so on the column head', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, head, sortMenu } = await list()
    expect(rows()).toBe('Aspen Birch Cedar Dogwood')
    expect(head(t.apps.col.name).getAttribute('aria-sort')).toBe('ascending')
    expect(head(t.apps.col.size).getAttribute('aria-sort')).toBe('none')
    expect(sortMenu().value).toBe('name-up')
    expect([...sortMenu().options].map((option) => option.textContent)).toEqual([
      'Name, A to Z',
      'Name, Z to A',
      'Size, largest first',
      'Size, smallest first',
      'Installed, newest first',
      'Installed, oldest first',
    ])
  })

  it('is sorted by a click on a column head, and turned around by the next click', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, head, sortMenu } = await list()
    await act(async () => {})
    fireEvent.click(within(head(t.apps.col.size)).getByRole('button'))
    await act(async () => {})
    expect(rows()).toBe('Birch Cedar Aspen Dogwood')
    expect(head(t.apps.col.size).getAttribute('aria-sort')).toBe('descending')
    expect(head(t.apps.col.name).getAttribute('aria-sort')).toBe('none')
    expect(sortMenu().value).toBe('size-down')

    fireEvent.click(within(head(t.apps.col.size)).getByRole('button'))
    expect(rows()).toBe('Aspen Cedar Birch Dogwood')
    expect(head(t.apps.col.size).getAttribute('aria-sort')).toBe('ascending')

    fireEvent.click(within(head(t.apps.col.name)).getByRole('button'))
    expect(rows()).toBe('Aspen Birch Cedar Dogwood')
    fireEvent.click(within(head(t.apps.col.name)).getByRole('button'))
    expect(rows()).toBe('Dogwood Cedar Birch Aspen')
    expect(head(t.apps.col.name).getAttribute('aria-sort')).toBe('descending')
  })

  it('is sorted by the Sort menu, also by the install date, which has no column', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, head, sortMenu } = await list()
    fireEvent.change(sortMenu(), { target: { value: 'installed-down' } })
    expect(rows()).toBe('Aspen Cedar Birch Dogwood')
    expect(head(t.apps.col.name).getAttribute('aria-sort')).toBe('none')
    expect(head(t.apps.col.size).getAttribute('aria-sort')).toBe('none')
    fireEvent.change(sortMenu(), { target: { value: 'installed-up' } })
    expect(rows()).toBe('Birch Cedar Aspen Dogwood')
    expect(screen.queryByRole('columnheader', { name: /Installed/ })).toBeNull()
  })

  it('lets an application take its place when its size arrives, and says how many are measured', async () => {
    const birch = pending<AppSizeView>()
    renderApp({ listApps: view }, (ipc) =>
      ipc.appSize.mockImplementation(async (key: AppKey) => (key.id === BIRCH.key.id ? birch.promise : SIZES[key.id]!)),
    )
    const { rows, sortMenu } = await list()
    await act(async () => {})
    // By name nothing is said about measuring.
    expect(screen.queryByText(/Measuring sizes/)).toBeNull()
    fireEvent.change(sortMenu(), { target: { value: 'size-down' } })
    await act(async () => {})
    expect(rows()).toBe('Cedar Aspen Birch Dogwood')
    expect(screen.getByText(t.apps.measuring(3, 4))).toBeTruthy()

    await act(async () => birch.resolve(SIZES[BIRCH.key.id]!))
    expect(rows()).toBe('Birch Cedar Aspen Dogwood')
    expect(screen.queryByText(/Measuring sizes/)).toBeNull()
  })

  it('keeps the open application open when the order changes', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, sortMenu } = await list()
    fireEvent.click(screen.getByText('Cedar'))
    expect(await screen.findByRole('heading', { name: 'Cedar' })).toBeTruthy()
    fireEvent.change(sortMenu(), { target: { value: 'name-down' } })
    expect(rows()).toBe('Dogwood Cedar Birch Aspen')
    expect(screen.getByRole('heading', { name: 'Cedar' })).toBeTruthy()
  })

  it('shows only what can be uninstalled, or only what is listed, and counts what is shown', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, showMenu } = await list()
    expect([...showMenu().options].map((option) => option.textContent)).toEqual(['All applications', 'Can be uninstalled', 'Listed only'])
    fireEvent.change(showMenu(), { target: { value: 'offered' } })
    expect(rows()).toBe('Aspen Cedar')
    expect(screen.getByText(t.apps.countOf(2, 4))).toBeTruthy()
    fireEvent.change(showMenu(), { target: { value: 'listed' } })
    expect(rows()).toBe('Birch Dogwood')
    fireEvent.change(showMenu(), { target: { value: 'all' } })
    expect(rows()).toBe('Aspen Birch Cedar Dogwood')
    expect(screen.getByText(t.apps.count(4))).toBeTruthy()
  })

  it('works together with the search, and "Clear filters" takes the Show filter back too', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { showMenu } = await list()
    fireEvent.change(showMenu(), { target: { value: 'listed' } })
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'aspen' } })
    expect(screen.getByText(t.apps.noMatch)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: t.apps.clearFilters }))
    const again = await list()
    expect(again.rows()).toBe('Aspen Birch Cedar Dogwood')
    expect(again.showMenu().value).toBe('all')
  })

  it('names the day in the details as "Installed or updated", and "Not known" without one', async () => {
    renderApp({ listApps: view }, answerSizes)
    await list()
    const fact = () => {
      const label = screen.getByText(t.apps.detail.installed)
      expect(label.textContent).toBe('Installed or updated')
      return label.parentElement!.querySelector('dd')!.textContent
    }
    fireEvent.click(screen.getByText('Aspen'))
    await screen.findByRole('heading', { name: 'Aspen' })
    expect(fact()).toBe(formatDay(2026, 3, 12))
    fireEvent.click(screen.getByText('Cedar'))
    await screen.findByRole('heading', { name: 'Cedar' })
    expect(fact()).toBe(formatDate(Date.UTC(2025, 7, 4, 12)))
    fireEvent.click(screen.getByText('Dogwood'))
    await screen.findByRole('heading', { name: 'Dogwood' })
    expect(fact()).toBe(t.size.notKnown)
  })

  it('holds the order while the window lives, also after another page was open', async () => {
    renderApp({ listApps: view }, answerSizes)
    const first = await list()
    fireEvent.change(first.sortMenu(), { target: { value: 'name-down' } })
    expect(first.rows()).toBe('Dogwood Cedar Birch Aspen')
    fireEvent.click(screen.getByRole('button', { name: t.routes.history }))
    fireEvent.click(await screen.findByRole('button', { name: t.routes.applications }))
    const second = await list()
    expect(second.rows()).toBe('Dogwood Cedar Birch Aspen')
    expect(second.sortMenu().value).toBe('name-down')
  })

  it('starts by name again in a new window', async () => {
    renderApp({ listApps: view }, answerSizes)
    const { rows, sortMenu } = await list()
    expect(sortMenu().value).toBe('name-up')
    expect(rows()).toBe('Aspen Birch Cedar Dogwood')
  })
})
