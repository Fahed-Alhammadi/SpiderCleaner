/**
 * The icon of an application, as the system shows it, beside its name.
 *
 * Until the picture is there, and when there is none, a neutral tile with the first letter of the name stands
 * in its place. Tile and picture have the same box, so nothing moves when the picture arrives. The icon is
 * decoration: a screen reader reads the name beside it, so the picture has an empty `alt` and the tile is hidden.
 *
 * The pictures are asked one by one through `ipc.appIcon`, never with the list, so the list is as fast as
 * without them. At most `MAX_AT_ONCE` calls run at a time. Each answer is kept for as long as the window
 * lives, by application: a row, the panel and the result page of one application share one call. A call that
 * is refused counts as "no icon" and is told to nobody. So does a call that has not answered after
 * `ANSWER_WITHIN_MS`: it gives its place to the next one, and what it answers later is not used.
 *
 * When the list of applications was read anew (`refreshIcons`), the listed applications are asked again in
 * the background: one of them may have been replaced by another version with another picture. The picture
 * that is shown stays until the new answer is there, so nothing blinks.
 *
 * The bytes are shown through a `blob:` address (`URL.createObjectURL`), which is all the content security
 * policy allows for a picture that is not part of the app. There is at most one address for each application
 * the window has seen, each for at most 256 KiB. An address is given back (`URL.revokeObjectURL`) only when
 * a newer picture of the same application took its place.
 */
import { createContext, useContext, useEffect, useState, useSyncExternalStore } from 'react'
import type { AppKey, Ipc } from './ipc'

export type IconLoader = Ipc['appIcon']

/** Who answers for the icons: `ipc.appIcon` of the window. Without one every icon is the letter tile. */
export const IconSource = createContext<IconLoader | null>(null)

/** How many icons are asked for at the same time. */
export const MAX_AT_ONCE = 4

/**
 * How long a call may take, in milliseconds. A read can hang for ever (a picture on a dead network path).
 * Without this limit four such calls would hold every place, and no other icon would be asked for.
 */
export const ANSWER_WITHIN_MS = 10_000

const SIZE_CLASS = { row: 'app-icon', panel: 'app-icon app-icon-panel', result: 'app-icon app-icon-result' } as const
export type AppIconSize = keyof typeof SIZE_CLASS

interface Kept {
  /** The address of the picture, null for "no icon", `undefined` while the first answer is not there. */
  known: string | null | undefined
  /** True while the application is asked again for a newer picture. */
  again: boolean
  /** The icons on the page that show this application. Told when `known` changed. */
  watchers: Set<() => void>
}

/** What is known about the icons, for one loader. A new loader (another backend, in a test) starts empty. */
interface Icons {
  loader: IconLoader
  kept: Map<string, Kept>
  running: number
  waiting: (() => void)[]
}

let icons: Icons | null = null
/** Counts up when "no icon" answers were forgotten, so the icons on the page ask again. */
let round = 0
const watchers = new Set<() => void>()
const watch = (onChange: () => void) => {
  watchers.add(onChange)
  return () => void watchers.delete(onChange)
}
const currentRound = () => round

const keyOf = (app: AppKey) => `${app.source}|${app.scope}|${app.id}`

function iconsOf(loader: IconLoader): Icons {
  if (icons?.loader !== loader) icons = { loader, kept: new Map(), running: 0, waiting: [] }
  return icons
}

/** Runs `work` when fewer than `MAX_AT_ONCE` are running, in the order they came. */
function inTurn<T>(all: Icons, work: () => Promise<T>): Promise<T> {
  return new Promise<T>((resolve) => {
    const start = () => {
      all.running += 1
      resolve(
        work().finally(() => {
          all.running -= 1
          all.waiting.shift()?.()
        }),
      )
    }
    if (all.running < MAX_AT_ONCE) start()
    else all.waiting.push(start)
  })
}

/**
 * Asks for one picture, in its turn. The address of the picture, null for "no icon", and `undefined` when
 * there was no answer: the call was refused, took longer than `ANSWER_WITHIN_MS`, or the web view could
 * make no address. Nothing is said about that.
 */
function ask(all: Icons, app: AppKey): Promise<string | null | undefined> {
  return inTurn(all, async () => {
    let timer: ReturnType<typeof setTimeout> | undefined
    const tooLate = new Promise<undefined>((resolve) => {
      timer = setTimeout(() => resolve(undefined), ANSWER_WITHIN_MS)
    })
    try {
      const picture = await Promise.race([all.loader(app), tooLate])
      if (picture === undefined) return undefined
      return picture ? URL.createObjectURL(picture) : null
    } catch {
      return undefined
    } finally {
      clearTimeout(timer)
    }
  })
}

const tell = (kept: Kept) => {
  for (const watcher of [...kept.watchers]) watcher()
}

function keptFor(loader: IconLoader, app: AppKey): Kept {
  const all = iconsOf(loader)
  const key = keyOf(app)
  const before = all.kept.get(key)
  if (before) return before
  const kept: Kept = { known: undefined, again: false, watchers: new Set() }
  all.kept.set(key, kept)
  void ask(all, app).then((address) => {
    // No answer is "no icon": the tile stays.
    kept.known = address ?? null
    tell(kept)
  })
  return kept
}

/** The address that is kept for an application, null for "no icon", `undefined` while it is not known. */
function known(loader: IconLoader, key: string): string | null | undefined {
  return icons?.loader === loader ? icons.kept.get(key)?.known : undefined
}

/**
 * Forgets every "no icon" answer, so each such application is asked once more. The pictures stay. Called
 * when the list of applications was read anew: an application that is new, or that got its icon since, then
 * gets its picture. Rust keeps no "no icon" answer either.
 */
export function forgetMissingIcons(): void {
  if (!icons) return
  let forgot = false
  for (const [key, kept] of icons.kept) {
    if (kept.known !== null) continue
    icons.kept.delete(key)
    forgot = true
  }
  if (!forgot) return
  round += 1
  for (const watcher of watchers) watcher()
}

/**
 * Called when the list of applications was read anew, with the applications it holds. Rust has forgotten
 * their pictures then, because one of them may have been replaced.
 *
 * - An application without an icon is asked once more (`forgetMissingIcons`).
 * - An application with a picture is asked again in the background. Its picture stays on the page until the
 *   answer is there. Then the new picture takes its place, or the tile when the answer is "no icon". When
 *   there is no answer (refused, too late) the picture stays as it is.
 * - An application that is still being asked is left alone, and so is one that is not in the list: a removed
 *   application keeps its picture for the pages that still show it.
 */
export function refreshIcons(listed: readonly AppKey[]): void {
  forgetMissingIcons()
  const all = icons
  if (!all) return
  for (const app of listed) {
    const kept = all.kept.get(keyOf(app))
    if (!kept || typeof kept.known !== 'string' || kept.again) continue
    kept.again = true
    void ask(all, app).then((address) => {
      kept.again = false
      if (address === undefined) return
      const old = kept.known
      kept.known = address
      tell(kept)
      // No icon on the page shows the old address from here on.
      if (typeof old === 'string') URL.revokeObjectURL?.(old)
    })
  }
}

/** The first letter of the name, as a capital. `?` when there is no name. */
function letterOf(name: string | null): string {
  const first = [...(name ?? '').trim()][0]
  return first ? first.toLocaleUpperCase() : '?'
}

/**
 * `app`: null where no application is known (the tile then shows the letter of `name`, and nothing is asked).
 * `name`: only for the letter of the tile.
 */
export function AppIcon({ app, name, size }: { app: AppKey | null; name: string | null; size: AppIconSize }) {
  const loader = useContext(IconSource)
  const asked = useSyncExternalStore(watch, currentRound, currentRound)
  const key = app ? keyOf(app) : null
  const source = app?.source
  const scope = app?.scope
  const id = app?.id
  // Counts up when an answer arrived, so the icon is drawn again from what is kept.
  const [, setArrived] = useState(0)
  // The address of a picture the web view could not draw.
  const [broken, setBroken] = useState<string | null>(null)

  // What is already known is shown at once: a page that is opened again does not blink.
  const shown = loader && key ? known(loader, key) : undefined

  useEffect(() => {
    if (!loader || !key || !source || !scope || id === undefined) return
    const kept = keptFor(loader, { source, scope, id })
    const draw = () => setArrived((count) => count + 1)
    kept.watchers.add(draw)
    // An answer that came between the drawing and this line.
    if (kept.known !== shown) draw()
    return () => void kept.watchers.delete(draw)
    // `shown` is what this drawing saw. It is no reason to subscribe again, so it is not in the list.
  }, [loader, key, source, scope, id, asked])

  const address = shown || null
  if (address && address !== broken) {
    return <img className={SIZE_CLASS[size]} src={address} alt="" draggable={false} onError={() => setBroken(address)} />
  }
  // The letter is drawn by the style sheet from the attribute: it is no text of the row, so the text of a
  // row is the name and nothing before it.
  return <span className={`${SIZE_CLASS[size]} app-icon-none`} aria-hidden="true" data-letter={letterOf(name)} />
}
