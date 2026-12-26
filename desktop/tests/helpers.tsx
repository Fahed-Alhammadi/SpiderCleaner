/**
 * Fakes for the screen tests. Every answer is a case of `fixtures.ts`, which the Rust tests produce too.
 * A call that a test did not fake rejects with the `internal` case, so nothing is answered by accident.
 */
import { render } from '@testing-library/react'
import { vi, type Mock } from 'vitest'
import { App } from '../src/App'
import { ipc as realIpc, type AppState, type Events, type Ipc, type JobProgress, type Navigate, type UpdateState } from '../src/ipc'
import { fixtures } from './fixtures'

export const internalError = fixtures.errors.find((error) => error.code === 'internal')!
export const errorCase = (code: string) => fixtures.errors.find((error) => error.code === code)!

export type FakeIpc = { [K in keyof Ipc]: Mock<Ipc[K]> }

export function fakeIpc(answers: Partial<{ [K in keyof Ipc]: Awaited<ReturnType<Ipc[K]>> }> = {}): FakeIpc {
  const fake = {} as Record<string, Mock>
  for (const name of Object.keys(realIpc)) fake[name] = vi.fn().mockRejectedValue(internalError)
  const defaults = {
    appState: fixtures.state.sample,
    updateState: fixtures.updates[0]!,
    getSettings: fixtures.settings.defaults,
    // No icon, as for an application that has none: every list asks for the icons of its rows.
    appIcon: null,
    // Not known, and nothing said about what an application keeps: the list asks for the size of every row and
    // an open panel for the data of its application.
    appSize: { bytes: null, complete: true },
    appData: { state: 'unsupported', places: [], totalBytes: 0, complete: true },
    ...answers,
  }
  for (const [name, value] of Object.entries(defaults)) fake[name] = vi.fn().mockResolvedValue(value)
  return fake as unknown as FakeIpc
}

export interface FakeEvents extends Events {
  emit: {
    appState: (state: AppState) => void
    jobProgress: (progress: JobProgress) => void
    updateState: (update: UpdateState) => void
    navigate: (navigate: Navigate) => void
  }
}

export function fakeEvents(): FakeEvents {
  const sets = { appState: new Set<(v: never) => void>(), jobProgress: new Set<(v: never) => void>(), updateState: new Set<(v: never) => void>(), navigate: new Set<(v: never) => void>() }
  const on = (set: Set<(v: never) => void>) => (handler: (v: never) => void) => {
    set.add(handler)
    return Promise.resolve(() => void set.delete(handler))
  }
  const emit = (set: Set<(v: never) => void>) => (value: unknown) => {
    for (const handler of set) handler(value as never)
  }
  return {
    onAppState: on(sets.appState) as Events['onAppState'],
    onJobProgress: on(sets.jobProgress) as Events['onJobProgress'],
    onUpdateState: on(sets.updateState) as Events['onUpdateState'],
    onNavigate: on(sets.navigate) as Events['onNavigate'],
    emit: {
      appState: emit(sets.appState),
      jobProgress: emit(sets.jobProgress),
      updateState: emit(sets.updateState),
      navigate: emit(sets.navigate),
    },
  }
}

export function renderApp(answers: Parameters<typeof fakeIpc>[0] = {}, prepare?: (ipc: FakeIpc) => void) {
  const ipc = fakeIpc(answers)
  prepare?.(ipc)
  const events = fakeEvents()
  const view = render(<App ipc={ipc as unknown as Ipc} events={events} />)
  return { ipc, events, ...view }
}

/** A promise that a test settles itself, for a call that is still on its way. */
export function pending<T>() {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

/**
 * Finds a path or an identifier on the screen. `PathText` puts each name of a path in an element of its own
 * (so a long path breaks after a slash), which is why the whole text is compared, not one text node.
 */
export const aPath =
  (path: string) =>
  (_content: string, element: Element | null): boolean =>
    element !== null && element.classList.contains('path') && element.textContent === path
