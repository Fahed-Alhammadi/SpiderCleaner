/**
 * How large an application is, in the list and in its details.
 *
 * The sizes are asked one by one through `ipc.appSize`, never with the list, so the list never waits for
 * one: on macOS a size is the files of the application added up, which takes a moment. At most `MAX_AT_ONCE`
 * calls run at a time, and never two for one application (Rust answers the second with "not known"). They
 * take their own turns, apart from the icons (`inTurn.ts`): together at most four and four calls are open.
 *
 * Each answer is kept for as long as the window lives, by application: the row and the details of one
 * application share one call. Until the first answer nothing is shown. A call that is refused counts as
 * "not known" and is told to nobody. A call that has not answered after `ANSWER_WITHIN_MS` gives its place
 * to the next one and counts as "not known" too, until it answers: a late size is still a true size.
 *
 * When the list of applications was read anew (`refreshSizes`), Rust has forgotten the sizes of the listed
 * applications, and they are asked again in the background. The number that is shown stays until the new
 * answer is there, so nothing blinks.
 *
 * A size that is not known is a dash with the words "Not known" for a screen reader, never a zero. A size
 * that could not be read to the end is a lower bound and says "more than".
 */
import { createContext, useContext, useEffect, useState } from 'react'
import { formatBytes } from './format'
import { inTurn, type Turns } from './inTurn'
import type { AppKey, AppSizeView, Ipc } from './ipc'
import { t } from './text'

export type SizeLoader = Ipc['appSize']

/** Who answers for the sizes: `ipc.appSize` of the window. Without one no size is shown. */
export const SizeSource = createContext<SizeLoader | null>(null)

/** How many sizes are asked for at the same time. */
export const MAX_AT_ONCE = 4

/** How long a call may hold its place, in milliseconds. A read can hang (an application on a dead network path). */
export const ANSWER_WITHIN_MS = 10_000

const NOT_KNOWN: AppSizeView = { bytes: null, complete: true }

interface Kept {
  /** `undefined` while the first answer is not there. */
  known: AppSizeView | undefined
  /** True while a call for this application is open, also one that lost its place for being slow. */
  asking: boolean
  /** The sizes on the page that show this application. Told when `known` changed. */
  watchers: Set<() => void>
}

/** What is known about the sizes, for one loader. A new loader (another backend, in a test) starts empty. */
interface Sizes extends Turns {
  loader: SizeLoader
  kept: Map<string, Kept>
}

let sizes: Sizes | null = null

const keyOf = (app: AppKey) => `${app.source}|${app.scope}|${app.id}`

function sizesOf(loader: SizeLoader): Sizes {
  if (sizes?.loader !== loader) sizes = { loader, kept: new Map(), running: 0, waiting: [] }
  return sizes
}

/** Only a number that can be a size is one. Anything else is "not known", never a made-up number. */
function read(answer: unknown): AppSizeView {
  const { bytes, complete } = (answer ?? {}) as Partial<AppSizeView>
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes < 0) return NOT_KNOWN
  return { bytes, complete: complete !== false }
}

const same = (a: AppSizeView | undefined, b: AppSizeView) => a !== undefined && a.bytes === b.bytes && a.complete === b.complete

/** Asks for one size, in its turn. What is shown stays until there is an answer or the time is over. */
function ask(all: Sizes, app: AppKey, kept: Kept): void {
  kept.asking = true
  const settle = (answer: AppSizeView) => {
    if (same(kept.known, answer)) return
    kept.known = answer
    for (const watcher of [...kept.watchers]) watcher()
  }
  void inTurn(all, MAX_AT_ONCE, async () => {
    // A refusal is "not known". Nothing is said about it.
    let asked: Promise<unknown>
    try {
      asked = Promise.resolve(all.loader(app))
    } catch {
      asked = Promise.resolve(null)
    }
    const call = asked.then(read, () => NOT_KNOWN)
    void call.then((answer) => {
      kept.asking = false
      settle(answer)
    })
    let timer: ReturnType<typeof setTimeout> | undefined
    const tooLate = new Promise<undefined>((resolve) => {
      timer = setTimeout(() => resolve(undefined), ANSWER_WITHIN_MS)
    })
    const answer = await Promise.race([call, tooLate])
    clearTimeout(timer)
    // Too slow: the place goes to the next one. The answer is still taken when it comes.
    if (answer === undefined) settle(NOT_KNOWN)
  })
}

function keptFor(loader: SizeLoader, app: AppKey): Kept {
  const all = sizesOf(loader)
  const key = keyOf(app)
  const before = all.kept.get(key)
  if (before) return before
  const kept: Kept = { known: undefined, asking: false, watchers: new Set() }
  all.kept.set(key, kept)
  ask(all, app, kept)
  return kept
}

/**
 * Called when the list of applications was read anew, with the applications it holds. Rust has forgotten
 * their sizes then: one of them may have been updated or replaced. Each one the window has a size for is
 * asked again in the background, also one whose size was not known. An application whose call is still
 * open is left alone, and so is one that is not in the list.
 */
export function refreshSizes(listed: readonly AppKey[]): void {
  const all = sizes
  if (!all) return
  for (const app of listed) {
    const kept = all.kept.get(keyOf(app))
    if (kept && !kept.asking) ask(all, app, kept)
  }
}

/** The size of an application. `undefined` while it is not known whether there is one. */
export function useAppSize(app: AppKey): AppSizeView | undefined {
  const loader = useContext(SizeSource)
  const { source, scope, id } = app
  const key = keyOf(app)
  // Counts up when an answer arrived, so the size is drawn again from what is kept.
  const [, setArrived] = useState(0)
  // What is already known is shown at once: a page that is opened again does not blink.
  const shown = loader && sizes?.loader === loader ? sizes.kept.get(key)?.known : undefined

  useEffect(() => {
    if (!loader) return
    const kept = keptFor(loader, { source, scope, id })
    const draw = () => setArrived((count) => count + 1)
    kept.watchers.add(draw)
    // An answer that came between the drawing and this line.
    if (kept.known !== shown) draw()
    return () => void kept.watchers.delete(draw)
    // `shown` is what this drawing saw. It is no reason to subscribe again, so it is not in the list.
  }, [loader, key, source, scope, id])

  return shown
}

/**
 * The sizes of several applications at once, for putting the list in order by size. While `wanted`, every
 * one of them is asked for (in turn, as above) and the caller is drawn again when an answer arrives. The
 * first value answers with what is known of one size now; the second counts the answers, so a list that
 * was sorted can tell that it must be sorted again.
 */
export function useAppSizes(apps: readonly AppKey[], wanted: boolean): [(app: AppKey) => AppSizeView | undefined, number] {
  const loader = useContext(SizeSource)
  const [arrived, setArrived] = useState(0)
  const keys = apps.map(keyOf).join('\n')

  useEffect(() => {
    if (!loader || !wanted) return
    const draw = () => setArrived((count) => count + 1)
    const all = apps.map((app) => keptFor(loader, app))
    for (const kept of all) kept.watchers.add(draw)
    // What arrived before this line.
    draw()
    return () => {
      for (const kept of all) kept.watchers.delete(draw)
    }
    // `keys` names the applications. The list itself is a new one with every drawing.
  }, [loader, wanted, keys])

  const sizeOf = (app: AppKey) => (loader && sizes?.loader === loader ? sizes.kept.get(keyOf(app))?.known : undefined)
  return [sizeOf, arrived]
}

/** A size in words: "184.3 MB", "more than 2.9 GB". Null: not known. */
export function sizeText(size: { bytes: number | null; complete: boolean }): string | null {
  if (size.bytes === null) return null
  return size.complete ? formatBytes(size.bytes) : t.size.moreThan(formatBytes(size.bytes))
}

/** The dash of a size that is not known. A screen reader reads the words. */
function NotKnown() {
  return (
    <>
      <span className="size-none" aria-hidden="true" />
      <span className="visually-hidden">{t.size.notKnown}</span>
    </>
  )
}

/**
 * The size in a row of the list. Nothing until the answer is there. "more than" stands on a small line of
 * its own above the number, so the row is as high as every other one.
 */
export function AppSizeCell({ app }: { app: AppKey }) {
  const size = useAppSize(app)
  if (!size) return null
  if (size.bytes === null) return <NotKnown />
  if (size.complete) return <>{formatBytes(size.bytes)}</>
  return (
    <>
      <span className="cell-sub">{t.size.moreThanLead}</span> <span className="size-bound">{formatBytes(size.bytes)}</span>
    </>
  )
}

/** The size in the details, in words: there is room for "Not known" there. Empty until the answer is there. */
export function AppSizeFact({ app }: { app: AppKey }) {
  const size = useAppSize(app)
  if (!size) return null
  return <>{sizeText(size) ?? t.size.notKnown}</>
}
