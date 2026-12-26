import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { AlertTriangle, CircleAlert, FlaskConical, Info, Lock, PackageX, Power } from 'lucide-react'
import { failureText, toFailure, useCore, type Core, type Failure } from './core'
import { IconSource } from './AppIcon'
import { SizeSource } from './AppSize'
import { events as tauriEvents, ipc as tauriIpc, type Events, type Ipc, type JobId } from './ipc'
import { defaultRoute, routes, type RouteId } from './routes'
import { About } from './screens/About'
import { Applications } from './screens/Applications'
import { History } from './screens/History'
import { Leftovers } from './screens/Leftovers'
import { Recovery } from './screens/Recovery'
import { Settings } from './screens/Settings'
import { t } from './text'
import { Banner, LoadingRows, OutcomeBadge, PageTitle, StateBlock } from './ui'
import iconUrl from '../src-tauri/icons/128x128@2x.png'

/** Follows the Appearance setting. `system` follows the system's setting, also when that changes. */
function useTheme(appearance: 'system' | 'light' | 'dark' | undefined) {
  useEffect(() => {
    const root = document.documentElement
    const query = typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)') : null
    const apply = () => {
      const dark = appearance === 'dark' || (appearance !== 'light' && Boolean(query?.matches))
      root.dataset.theme = dark ? 'dark' : 'light'
    }
    apply()
    query?.addEventListener('change', apply)
    return () => query?.removeEventListener('change', apply)
  }, [appearance])
}

/** F5 alone or with any modifier, and Cmd or Ctrl with Shift and R: what a web view reloads the page on. */
function isReloadKey(event: KeyboardEvent): boolean {
  if (event.key === 'F5') return true
  return (event.metaKey || event.ctrlKey) && event.shiftKey && !event.altKey && event.key.toLowerCase() === 'r'
}

/**
 * True when the point lies in the selected text, as the web view itself decides it: the place in the text
 * that a click there would reach is asked for, and it must lie in the range. A web view that cannot be
 * asked gets no: then the menu stays closed, and copying by the keys still works.
 */
function pointInSelection(range: Range, x: number, y: number): boolean {
  let node: Node | null = null
  let offset = 0
  if (typeof document.caretPositionFromPoint === 'function') {
    const caret = document.caretPositionFromPoint(x, y)
    node = caret?.offsetNode ?? null
    offset = caret?.offset ?? 0
  } else if (typeof document.caretRangeFromPoint === 'function') {
    const caret = document.caretRangeFromPoint(x, y)
    node = caret?.startContainer ?? null
    offset = caret?.startOffset ?? 0
  }
  if (!node) return false
  try {
    return range.isPointInRange(node, offset)
  } catch {
    return false
  }
}

/**
 * True when the point lies on one of the boxes the selected text is drawn in, give or take two pixels. The
 * place in the text alone is not enough: for a point in the empty space after the end of a line, the web
 * view names the last place of that line, which may be the end of the selection. A web view that cannot
 * be asked for the boxes gets no.
 */
function pointOnSelectedBoxes(range: Range, x: number, y: number): boolean {
  if (typeof range.getClientRects !== 'function') return false
  const slack = 2
  for (const box of Array.from(range.getClientRects())) {
    if (box.width <= 0 || box.height <= 0) continue
    if (x >= box.left - slack && x <= box.right + slack && y >= box.top - slack && y <= box.bottom + slack) return true
  }
  return false
}

/**
 * True where the web view's own menu is useful: in a field that takes text, and on selected text (copy).
 * The click must be on the field or on what is selected. Text that is selected somewhere else does not open
 * the menu here, and neither does the rest of a paragraph of which one word is selected: in a web view the
 * menu of such a place offers "Reload" and "Back".
 */
function keepsContextMenu(event: MouseEvent): boolean {
  const target = event.target
  if (target instanceof HTMLTextAreaElement) return true
  if (target instanceof HTMLInputElement) {
    return ['text', 'search', 'url', 'email', 'number', 'password', 'tel'].includes(target.type)
  }
  if (target instanceof HTMLElement && target.isContentEditable) return true
  // Text selected inside a field is a collapsed selection for the page, so it does not count here.
  const selection = window.getSelection()
  if (!selection || selection.isCollapsed || selection.rangeCount === 0 || !(target instanceof Node)) return false
  const range = selection.getRangeAt(0)
  if (range.toString() === '') return false
  // On the element that holds the selected text, or on an element inside the selection. Not on a box
  // around it.
  const holder = range.commonAncestorContainer
  const within =
    holder === target || (holder.nodeType === Node.TEXT_NODE ? holder.parentNode === target : holder.contains(target))
  if (!within || !range.intersectsNode(target)) return false
  // And on the selected part of it, not beside it: the place in the text and the drawn boxes must both agree.
  return (
    pointInSelection(range, event.clientX, event.clientY) && pointOnSelectedBoxes(range, event.clientX, event.clientY)
  )
}

/** `ipc` and `events` can be replaced: by fakes in tests, by the sample backend in a plain browser. */
export function App({ ipc = tauriIpc, events = tauriEvents }: { ipc?: Ipc; events?: Events }) {
  const core = useCore(ipc, events)
  const [routeId, setRouteId] = useState<RouteId>(defaultRoute)
  const [about, setAbout] = useState(false)
  const [removal, setRemoval] = useState<JobId | null>(null)
  const [tick, setTick] = useState(0)
  const [shellFailure, setShellFailure] = useState<Failure | null>(null)
  const [shellNote, setShellNote] = useState('')
  useTheme(core.settings?.appearance)

  const { setRebuilt } = core
  const go = useCallback(
    (next: RouteId, options: { about?: boolean; removal?: JobId | null } = {}) => {
      setRouteId((old) => {
        if (old === 'recovery' && next !== 'recovery') setRebuilt(null)
        return next
      })
      setAbout(options.about ?? false)
      setRemoval(options.removal ?? null)
      setShellNote('')
      // A refused step of the shell belongs to the screen it happened on.
      setShellFailure(null)
    },
    [setRebuilt],
  )

  useEffect(() => {
    let stop: (() => void) | null = null
    let current = true
    events.onNavigate((navigate) => go('settings', { about: navigate.to === 'about' })).then(
      (unlisten) => {
        if (current) stop = unlisten
        else unlisten()
      },
      () => {},
    )
    return () => {
      current = false
      stop?.()
    }
  }, [events, go])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // The web view's own reload keys (F5, with or without a modifier, and Cmd or Ctrl with Shift and R) are
      // taken away: a reload while a dialog is open or a job runs would lose the screen that shows the result.
      if (isReloadKey(event)) {
        event.preventDefault()
        return
      }
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) return
      const index = ['1', '2', '3', '4', '5'].indexOf(event.key)
      if (index >= 0) {
        event.preventDefault()
        go(routes[index]!.id)
      } else if (event.key === ',' && event.metaKey) {
        event.preventDefault()
        go('settings')
      } else if (event.key === 'f') {
        const field = document.querySelector<HTMLInputElement>('[data-search]')
        if (field) {
          event.preventDefault()
          field.focus()
          field.select()
        }
      } else if (event.key === 'r') {
        // Reads the list again. It never reloads the window.
        event.preventDefault()
        setTick((value) => value + 1)
      }
    }
    // The web view's own menu offers "Reload" and "Back". It stays only where it is needed: in a text field
    // and on selected text (copy, paste).
    const onMenu = (event: MouseEvent) => {
      if (!keepsContextMenu(event)) event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    window.addEventListener('contextmenu', onMenu)
    return () => {
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('contextmenu', onMenu)
    }
  }, [go])

  const state = core.state
  const engine = state?.engine
  const route = routes.find((r) => r.id === routeId) ?? routes[0]!

  const rebuild = async () => {
    setShellFailure(null)
    setShellNote('')
    try {
      const answer = await ipc.rebuildJournal()
      if (answer.status === 'declined') {
        setShellNote(t.banner.rebuildDeclined)
        return
      }
      core.setState(answer.state)
      if (answer.state.engine.mode !== 'unavailable') core.setRebuilt(answer.state.engine.report)
      setRouteId('recovery')
      setAbout(false)
      setTick((value) => value + 1)
    } catch (error) {
      setShellFailure(toFailure(error))
    }
  }

  const resetSample = async () => {
    setShellFailure(null)
    try {
      const answer = await ipc.resetSampleData()
      if (answer.status === 'done') core.setState(answer.state)
    } catch (error) {
      setShellFailure(toFailure(error))
    }
  }

  let screen
  if (core.startFailed) {
    screen = (
      <Plain title={route.label}>
        <StateBlock icon={CircleAlert} heading={t.unavailable.startFailedHeading} tone="danger">
          <p>{t.unavailable.startFailedBody}</p>
        </StateBlock>
      </Plain>
    )
  } else if (!state || !engine) {
    screen = (
      <Plain title={route.label}>
        <LoadingRows />
      </Plain>
    )
  } else if (route.id === 'settings') {
    screen = about ? (
      <About core={core} onBack={() => go('settings')} />
    ) : (
      <Settings core={core} onAbout={() => go('settings', { about: true })} />
    )
  } else if (engine.mode === 'unavailable') {
    // No list is called here, and no sample row is ever shown.
    screen = (
      <Plain title={route.label}>
        <StateBlock
          icon={PackageX}
          heading={t.unavailable.heading[engine.reason]}
          action={
            engine.canResetSample ? (
              <button type="button" className="button" disabled={Boolean(state.job)} onClick={() => void resetSample()}>
                {t.settings.reset}
              </button>
            ) : undefined
          }
        >
          <p>{t.unavailable.body[engine.reason]}</p>
        </StateBlock>
      </Plain>
    )
  } else if (route.id === 'applications') {
    screen = <Applications core={core} tick={tick} onLeftovers={(job) => go('leftovers', { removal: job })} />
  } else if (route.id === 'leftovers') {
    screen = <Leftovers key={removal ?? 'none'} core={core} tick={tick} initialRemoval={removal} onRecovery={() => go('recovery')} />
  } else if (route.id === 'recovery') {
    screen = <Recovery core={core} tick={tick} />
  } else {
    screen = <History core={core} tick={tick} />
  }

  return (
    <div className="shell">
      <nav className="sidebar" aria-label={t.navLabel}>
        <div className="brand">
          <img src={iconUrl} alt="" width={32} height={32} />
          <span className="brand-name">{t.appName}</span>
        </div>
        <ul className="nav">
          {routes.map((r) => {
            const Icon = r.icon
            const active = r.id === route.id
            const count = r.id === 'recovery' ? core.attention : 0
            return (
              <li key={r.id}>
                <button
                  type="button"
                  className="nav-item"
                  aria-current={active ? 'page' : undefined}
                  title={r.label}
                  onClick={() => go(r.id)}
                >
                  <Icon size={18} strokeWidth={1.75} aria-hidden="true" />
                  <span className="nav-label">{r.label}</span>
                  {count > 0 && (
                    <span className="nav-count" title={t.recovery.attentionCount(count)}>
                      <span aria-hidden="true">{count}</span>
                      <span className="visually-hidden">, {t.recovery.attentionCount(count)}</span>
                    </span>
                  )}
                </button>
              </li>
            )
          })}
        </ul>
        {core.update?.state === 'ready' && (
          <div className="sidebar-foot">
            <button
              type="button"
              className="button primary update-button"
              title={t.settings.update.ready(core.update.version)}
              disabled={Boolean(state?.job)}
              onClick={() => {
                setShellFailure(null)
                ipc.updateRestart().catch((error: unknown) => setShellFailure(toFailure(error)))
              }}
            >
              <Power size={16} strokeWidth={1.75} aria-hidden="true" />
              <span className="nav-label">{t.settings.restart}</span>
            </button>
          </div>
        )}
      </nav>

      <div className="frame">
        <div className="banners" role="region" aria-label={t.banner.regionLabel}>
          {engine?.mode === 'sample' && (
            <Banner tone="info" icon={FlaskConical}>
              {t.banner.sample}
            </Banner>
          )}
          {engine && engine.mode !== 'unavailable' && engine.readOnly && (
            <Banner
              tone="warning"
              icon={Lock}
              action={
                <button type="button" className="button" onClick={() => void core.refresh()}>
                  {t.common.checkAgain}
                </button>
              }
            >
              {t.banner.readOnly}
            </Banner>
          )}
          {engine && engine.mode !== 'unavailable' && engine.journalDamaged !== null && (
            <Banner
              tone="danger"
              icon={AlertTriangle}
              action={
                <button
                  type="button"
                  className="button"
                  disabled={Boolean(state?.job) || engine.readOnly}
                  onClick={() => void rebuild()}
                >
                  {t.banner.startNewJournal}
                </button>
              }
            >
              {t.banner.journalDamaged(engine.journalDamaged)}
            </Banner>
          )}
          {shellFailure && (
            <Banner
              tone="danger"
              icon={CircleAlert}
              alert
              action={
                <button type="button" className="button quiet" onClick={() => setShellFailure(null)}>
                  {t.common.dismiss}
                </button>
              }
            >
              {failureText(shellFailure)}
            </Banner>
          )}
          {core.refreshFailure && (
            <Banner tone="danger" icon={CircleAlert} alert>
              {failureText(core.refreshFailure)}
            </Banner>
          )}
          {core.ended && (
            <div className="banner tone-info ended-job" role="status">
              <Info size={16} strokeWidth={1.75} aria-hidden="true" />
              <p className="banner-text">
                {core.ended.is === 'unseen' ? t.job.ended.unseenHeading : t.job.ended.heading}{' '}
                <span className="ended-kind">{t.job.kind[core.ended.kind]}</span>{' '}
                {core.ended.is === 'failed' ? (
                  <span>{failureText(core.ended.failure)}</span>
                ) : core.ended.outcome ? (
                  <OutcomeBadge outcome={core.ended.outcome} />
                ) : (
                  <span>{t.job.ended.unknownOutcome}</span>
                )}
              </p>
              <button
                type="button"
                className="button"
                onClick={() => {
                  core.setEnded(null)
                  go('history')
                  setTick((value) => value + 1)
                }}
              >
                {t.job.ended.history}
              </button>
              <button type="button" className="button quiet" onClick={() => core.setEnded(null)}>
                {t.job.ended.dismiss}
              </button>
            </div>
          )}
          {shellNote && (
            <p className="inline-note shell-note" role="status">
              {shellNote}
            </p>
          )}
        </div>
        <main className="content">
          {/* Every screen asks for the icons of its applications here, and the list for their sizes. */}
          <IconSource.Provider value={ipc.appIcon}>
            <SizeSource.Provider value={ipc.appSize}>{screen}</SizeSource.Provider>
          </IconSource.Provider>
        </main>
        <JobStrip core={core} />
      </div>
    </div>
  )
}

function Plain({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle key={title}>{title}</PageTitle>
          </div>
        </header>
        {children}
      </div>
    </section>
  )
}

/**
 * Below the content while a job runs. The stage is announced, the count is not.
 * Only the Cancel button stops a job. Escape never does.
 */
function JobStrip({ core }: { core: Core }) {
  const job = core.state?.job
  const [failure, setFailure] = useState<Failure | null>(null)
  if (!job) return null
  const progress = core.progress && core.progress.job === job.job ? core.progress : null
  const stage = progress?.stage ?? job.stage
  const done = progress?.done ?? job.done
  const total = progress?.total ?? job.total
  // Rust reports a job only after the person said yes. One without a stage has just started: it can be
  // cancelled like any other. The hint to answer the dialog belongs to the screen that waits (`PlanWait`).
  return (
    <div className="job-strip">
      <div className="job-strip-text">
        <p className="job-strip-stage" role="status">
          {`${t.job.kind[job.kind]}: ${stage ? t.job.stage[stage] : t.job.preparing}`}
        </p>
        {job.kind === 'uninstall' && <p className="note">{t.job.uninstallerNote}</p>}
        {failure && <p className="note">{failureText(failure)}</p>}
      </div>
      <progress className="progress" max={Math.max(total, 1)} value={done} aria-label={t.job.kind[job.kind]} />
      <span className="job-strip-count num">{t.job.count(done, total)}</span>
      <button
        type="button"
        className="button"
        disabled={job.cancelRequested}
        onClick={() => core.ipc.cancelJob().catch((error: unknown) => setFailure(toFailure(error)))}
      >
        {job.cancelRequested ? t.job.cancelRequested : t.job.cancel}
      </button>
    </div>
  )
}
