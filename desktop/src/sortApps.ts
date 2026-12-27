/**
 * The order of the list of applications.
 *
 * By name, by size or by the day the system says an application was installed or last updated. An
 * application whose size or day is not known stands at the end in both directions: "not known" is never
 * counted as zero or as the oldest day. A size that could not be read to the end ("more than") is sorted
 * as the number that was read. Applications that are equal in what is sorted by stand in the order of
 * their names.
 *
 * The order is for looking only. Nothing is chosen, offered or decided by it.
 */
import type { AppEntry, AppSizeView, InstalledWhen, Ipc } from './ipc'

export type SortKey = 'name' | 'size' | 'installed'

export interface SortOrder {
  key: SortKey
  /** Name: Z to A. Size: the largest first. Installed: the newest first. */
  descending: boolean
}

/** Every order the Sort menu offers, in its order. The first is the one the list starts with. */
export const SORT_ORDERS: readonly SortOrder[] = [
  { key: 'name', descending: false },
  { key: 'name', descending: true },
  { key: 'size', descending: true },
  { key: 'size', descending: false },
  { key: 'installed', descending: true },
  { key: 'installed', descending: false },
]

export const DEFAULT_ORDER: SortOrder = SORT_ORDERS[0]!

/** The order as one word, for the value of a menu entry. */
export const orderId = (order: SortOrder) => `${order.key}-${order.descending ? 'down' : 'up'}`

export function orderOf(id: string): SortOrder {
  return SORT_ORDERS.find((order) => orderId(order) === id) ?? DEFAULT_ORDER
}

/**
 * The order a click on a column head gives: the first click sorts by that column the way a person most
 * often wants it (names from A, the largest first), a click on the column that is sorted by turns it around.
 */
export function afterClick(now: SortOrder, key: SortKey): SortOrder {
  if (now.key === key) return { key, descending: !now.descending }
  return { key, descending: key !== 'name' }
}

/**
 * The instant of an install date in this computer's time. A calendar day (Windows) is the start of that day
 * here. Null: not known, also for a value that is no date.
 */
export function installedMs(when: InstalledWhen | null | undefined): number | null {
  if (!when) return null
  const ms = when.kind === 'day' ? new Date(when.year, when.month - 1, when.day).getTime() : when.kind === 'at' ? when.ms : NaN
  return typeof ms === 'number' && Number.isFinite(ms) ? ms : null
}

const byName = (a: AppEntry, b: AppEntry) =>
  a.name.localeCompare(b.name) || a.key.id.localeCompare(b.key.id) || a.key.source.localeCompare(b.key.source)

/** A new list in the given order. `sizeOf` answers with what is known of a size now, if anything. */
export function sortApps(
  apps: readonly AppEntry[],
  order: SortOrder,
  sizeOf: (app: AppEntry) => AppSizeView | undefined,
): AppEntry[] {
  const list = [...apps]
  if (order.key === 'name') return list.sort(order.descending ? (a, b) => byName(b, a) : byName)
  const value = (app: AppEntry) => (order.key === 'size' ? (sizeOf(app)?.bytes ?? null) : installedMs(app.installed))
  const values = new Map(list.map((app) => [app, value(app)]))
  const turn = order.descending ? -1 : 1
  return list.sort((a, b) => {
    const [x, y] = [values.get(a) ?? null, values.get(b) ?? null]
    if (x === null || y === null) return x === y ? byName(a, b) : x === null ? 1 : -1
    return (x - y) * turn || byName(a, b)
  })
}

/**
 * The order the list was last put in, for as long as the window lives: it holds when another page was
 * opened in between. Kept by backend, never stored: the next start begins by name again.
 */
const kept = new WeakMap<Ipc, SortOrder>()

export const keptOrder = (ipc: Ipc): SortOrder => kept.get(ipc) ?? DEFAULT_ORDER

export function keepOrder(ipc: Ipc, order: SortOrder): void {
  kept.set(ipc, order)
}
