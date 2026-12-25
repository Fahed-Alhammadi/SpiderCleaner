/**
 * What every screen shares: the state of the app as Rust reports it, the updater's state, the settings, and
 * the one way a plan is made and run.
 */
import { useCallback, useEffect, useRef, useState } from 'react'
import {
  isIpcError,
  type AppState,
  type Events,
  type Ipc,
  type IpcError,
  type JobKind,
  type JobOutcome,
  type JobProgress,
  type JobResult,
  type PlanId,
  type PlanView,
  type RunningJob,
  type Settings,
  type StartupView,
  type UpdateState,
} from './ipc'
import { t } from './text'

/** A refused call as the screens keep it. `null` code: the answer was not an `IpcError` at all. */
export interface Failure {
  code: IpcError['code'] | null
  detail: string | null
}

export function toFailure(error: unknown): Failure {
  return isIpcError(error) ? { code: error.code, detail: error.detail } : { code: null, detail: null }
}

export function failureText(failure: Failure): string {
  return failure.code ? t.errors.byCode[failure.code] : t.errors.unknown
}

/**
 * A job whose result no screen can show, so the shell does, until it is dismissed.
 * - `result` and `failed`: the person had left the screen that started it. That screen is gone.
 * - `unseen`: this page did not start it. The window was loaded again while a dialog was open or the job ran,
 *   so the answer of `runPlan` went to a page that no longer exists. The outcome is read from the history.
 *   Null: the history could not be read or does not name the job yet. The banner then points to History.
 */
export type EndedJob =
  | { is: 'result'; kind: JobKind; outcome: JobOutcome }
  | { is: 'failed'; kind: JobKind; failure: Failure }
  | { is: 'unseen'; kind: JobKind; outcome: JobOutcome | null }

/** How many of the newest history entries are read to find a job that ended unseen. */
const UNSEEN_HISTORY = 20

export interface Core {
  ipc: Ipc
  /** Null until the first answer. */
  state: AppState | null
  /** True when the app could not be asked at all. */
  startFailed: boolean
  /** The updater's state. Written by the first read and by the `update-state` events, by nothing else. */
  update: UpdateState | null
  settings: Settings | null
  /** Set when the settings or the updater's state could not be read. `loadSettings` tries again. */
  settingsFailure: Failure | null
  progress: JobProgress | null
  /** Set after a journal was rebuilt, until Recovery is left. */
  rebuilt: StartupView | null
  /** How many items of the recovery folder need a person. Always what the state says: Rust keeps it current. */
  attention: number
  /** Set when "Check again" was refused, until it works. */
  refreshFailure: Failure | null
  ended: EndedJob | null
  setState: (state: AppState) => void
  setSettings: (settings: Settings) => void
  setRebuilt: (report: StartupView | null) => void
  setEnded: (ended: EndedJob | null) => void
  /** Called by the runner before it starts a plan: the runner of this page will show how that plan ends. */
  claim: (plan: PlanId) => void
  loadSettings: () => void
  /** "Check again": takes the lock and reads the state anew. */
  refresh: () => Promise<void>
  /** Reads the state once more. Used after a job: an answer that an event has overtaken is dropped. */
  syncState: () => Promise<void>
}

export function useCore(ipc: Ipc, events: Events): Core {
  const [state, setState] = useState<AppState | null>(null)
  const [startFailed, setStartFailed] = useState(false)
  const [update, setUpdate] = useState<UpdateState | null>(null)
  const [settings, setSettings] = useState<Settings | null>(null)
  const [progress, setProgress] = useState<JobProgress | null>(null)
  const [rebuilt, setRebuilt] = useState<StartupView | null>(null)
  const [settingsFailure, setSettingsFailure] = useState<Failure | null>(null)
  const [refreshFailure, setRefreshFailure] = useState<Failure | null>(null)
  const [ended, setEnded] = useState<EndedJob | null>(null)
  // Counts the states that were taken in. An answer that was asked for before the last of them is older.
  const taken = useRef(0)

  // The plans a runner of this page started, and the job the last state named.
  const claimed = useRef(new Set<PlanId>())
  const lastJob = useRef<RunningJob | null>(null)
  const claim = useCallback((plan: PlanId) => void claimed.current.add(plan), [])

  const applyState = useCallback(
    (next: AppState) => {
      taken.current += 1
      const before = lastJob.current
      lastJob.current = next.job
      setState(next)
      if (!next.job) setProgress(null)
      // A job is gone that no runner of this page waits for: nothing here will get its result.
      if (before && !next.job && !claimed.current.has(before.plan)) {
        const unseen = (outcome: JobOutcome | null) => setEnded({ is: 'unseen', kind: before.kind, outcome })
        ipc.listHistory(UNSEEN_HISTORY).then(
          (history) => unseen(history.jobs.find((job) => job.plan === before.plan)?.outcome ?? null),
          () => unseen(null),
        )
      }
    },
    [ipc],
  )

  const loadSettings = useCallback(() => {
    setSettingsFailure(null)
    // The updater's state: only when no event has brought one yet.
    ipc.updateState().then(
      (next) => setUpdate((old) => old ?? next),
      (error: unknown) => setSettingsFailure(toFailure(error)),
    )
    ipc.getSettings().then(
      (next) => setSettings(next),
      (error: unknown) => setSettingsFailure(toFailure(error)),
    )
  }, [ipc])

  useEffect(() => {
    let current = true
    const stops: (() => void)[] = []
    const keep = (stop: () => void) => {
      if (current) stops.push(stop)
      else stop()
    }
    // Listen first, then read once: an event that was sent before is not sent again.
    const listening = Promise.allSettled([
      events.onAppState((next) => current && applyState(next)).then(keep),
      events.onJobProgress((next) => {
        if (!current) return
        setProgress(next)
        // The job of the state follows the progress, so every part of the window shows the same stage.
        setState((old) =>
          old?.job && (old.job.job === null || old.job.job === next.job)
            ? { ...old, job: { ...old.job, job: next.job, stage: next.stage, done: next.done, total: next.total } }
            : old,
        )
      }).then(keep),
      events.onUpdateState((next) => current && setUpdate(next)).then(keep),
    ])
    void listening.then(() => {
      if (!current) return
      ipc.appState().then(
        (next) => current && applyState(next),
        () => current && setStartFailed(true),
      )
      loadSettings()
    })
    return () => {
      current = false
      for (const stop of stops) stop()
    }
  }, [ipc, events, applyState, loadSettings])

  const refresh = useCallback(async () => {
    try {
      applyState(await ipc.refreshState())
      setRefreshFailure(null)
    } catch (error) {
      // The state that is shown stays, and the shell says that the check did not work.
      setRefreshFailure(toFailure(error))
    }
  }, [ipc, applyState])

  const syncState = useCallback(async () => {
    const asked = taken.current
    try {
      const next = await ipc.appState()
      if (taken.current === asked) applyState(next)
    } catch {
      // The events still come. Nothing to say.
    }
  }, [ipc, applyState])

  const attention = state && state.engine.mode !== 'unavailable' ? state.engine.report.needsAttention.length : 0

  return {
    ipc,
    state,
    startFailed,
    update,
    settings,
    settingsFailure,
    progress,
    rebuilt,
    attention,
    refreshFailure,
    ended,
    setState: applyState,
    setSettings,
    setRebuilt,
    setEnded,
    claim,
    loadSettings,
    refresh,
    syncState,
  }
}

/** Why nothing can be planned or run now, as a sentence, or null when it can. */
export function blockedReason(core: Core): string | null {
  const state = core.state
  if (!state || state.engine.mode === 'unavailable') return t.errors.byCode.unavailable
  if (state.job) return t.disabled.jobRunning
  if (state.engine.readOnly) return t.disabled.readOnly
  if (state.engine.journalDamaged !== null) return t.disabled.journalDamaged
  return null
}

// ---- One plan, one confirmation, one run -----------------------------------------------------------------------

export type Run =
  | { is: 'idle' }
  /** The person said no in the native dialog. */
  | { is: 'declined' }
  | { is: 'planning' }
  /** The plan is made. The native dialog is open, or the job runs. */
  | { is: 'waiting'; plan: PlanView }
  | { is: 'result'; plan: PlanView; result: JobResult }
  | { is: 'failed'; failure: Failure }

export interface Runner {
  run: Run
  /** Makes the plan and starts it straight away. Rust asks in its own dialog before anything changes. */
  start: (makePlan: () => Promise<PlanView>) => Promise<Run>
  reset: () => void
}

/**
 * The window never asks "are you sure" itself. It makes a plan, hands the plan's ID to `runPlan`, and shows
 * what it got back. When the dialog has closed without a job, focus goes back to the button that started it.
 */
export function useRunner(core: Core): Runner {
  const { ipc, setEnded, syncState, claim } = core
  const [run, setRun] = useState<Run>({ is: 'idle' })
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])

  // The button that started the run. When the person says no, the focus goes back to it. A screen may have
  // taken the button away while the dialog was open and drawn a new one since: then the button with the same
  // words takes the focus. The screen's main action is the last choice, for a web view that did not focus the
  // button on the click (WebKit on macOS does not). All of this happens after the screen has drawn the
  // "declined" state: before that the button may still be disabled, and a disabled button cannot take the focus.
  const opener = useRef<{ button: HTMLElement; words: string } | null>(null)
  useEffect(() => {
    if (run.is !== 'declined') return
    const from = opener.current
    const usable = (button: HTMLElement | null | undefined): button is HTMLButtonElement =>
      button instanceof HTMLButtonElement && button.isConnected && !button.disabled
    const same = usable(from?.button)
      ? from.button
      : [...document.querySelectorAll<HTMLButtonElement>('main button')].find(
          (button) => usable(button) && from !== null && button.textContent === from.words,
        )
    ;(same ?? document.querySelector<HTMLElement>('[data-run-opener]'))?.focus()
  }, [run])

  const start = useCallback(
    async (makePlan: () => Promise<PlanView>): Promise<Run> => {
      const active = document.activeElement
      opener.current =
        active instanceof HTMLButtonElement ? { button: active, words: active.textContent ?? '' } : null
      const settle = (next: Run): Run => {
        if (alive.current) setRun(next)
        return next
      }
      settle({ is: 'planning' })
      let plan: PlanView | null = null
      try {
        plan = await makePlan()
        settle({ is: 'waiting', plan })
        claim(plan.id)
        const outcome = await ipc.runPlan(plan.id)
        void syncState()
        if (outcome.status === 'declined') {
          return settle({ is: 'declined' })
        }
        // The person went to another screen while the job ran: this screen is gone. The shell shows how the
        // job ended, so a failed or unverified step is never lost.
        if (!alive.current) setEnded({ is: 'result', kind: plan.kind, outcome: outcome.result.outcome })
        return settle({ is: 'result', plan, result: outcome.result })
      } catch (error) {
        const failure = toFailure(error)
        if (plan) {
          // The plan will not be run from here. Rust forgets it too, also where a refused start kept it.
          void ipc.discardPlan(plan.id).catch(() => {})
          void syncState()
          if (!alive.current) setEnded({ is: 'failed', kind: plan.kind, failure })
        }
        return settle({ is: 'failed', failure })
      }
    },
    [ipc, setEnded, syncState, claim],
  )

  const reset = useCallback(() => setRun({ is: 'idle' }), [])
  return { run, start, reset }
}

/** Reads a list when the screen opens and whenever `tick` changes ("Refresh", Cmd or Ctrl with R). */
export function useLoad<T>(load: () => Promise<T>, tick: number, enabled = true) {
  const [data, setData] = useState<T | null>(null)
  const [failure, setFailure] = useState<Failure | null>(null)
  const [loading, setLoading] = useState(enabled)
  const [again, setAgain] = useState(0)
  const loadRef = useRef(load)
  loadRef.current = load

  useEffect(() => {
    if (!enabled) return
    let current = true
    setLoading(true)
    loadRef.current().then(
      (next) => {
        if (!current) return
        setData(next)
        setFailure(null)
        setLoading(false)
      },
      (error) => {
        if (!current) return
        // The list that was shown stays.
        setFailure(toFailure(error))
        setLoading(false)
      },
    )
    return () => {
      current = false
    }
  }, [tick, again, enabled])

  const reload = useCallback(() => setAgain((value) => value + 1), [])
  return { data, failure, loading, reload, setData }
}
