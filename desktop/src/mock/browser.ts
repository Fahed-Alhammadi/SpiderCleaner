/**
 * The sample backend for a plain browser run. Options come from the address, for example
 * `?scenario=release`, `?scenario=system-linux` (also `system-macos`, `system-windows`), `?seeded=1`, `?apps=300`, `?appearance=dark`, `?links=0`, `?update=ready`, `?step=0`,
 * `?fails=lumavane-notes` (the uninstaller of the application with that identifier fails).
 * The browser's own confirm box stands in for the native dialog of the app.
 */
import { APPEARANCES, type Appearance } from '../ipc'
import { createMockBackend, type MockBackend, type Scenario } from './backend'
import { manySampleApps } from './sample'

const SCENARIOS: Scenario[] = [
  'sample',
  'release',
  'sample-damaged',
  'disk-full',
  'read-only',
  'journal-damaged',
  'system-macos',
  'system-linux',
  'system-windows',
]

export function browserBackend(): Pick<MockBackend, 'ipc' | 'events'> {
  const params = new URLSearchParams(window.location.search)
  const scenario = SCENARIOS.find((name) => name === params.get('scenario')) ?? 'sample'
  const appearance = APPEARANCES.find((name) => name === params.get('appearance')) as Appearance | undefined
  const count = Number(params.get('apps'))
  const step = params.get('step')
  const backend = createMockBackend({
    scenario,
    appearance,
    seeded: params.has('seeded'),
    links: params.get('links') !== '0',
    fails: params.get('fails') ?? undefined,
    apps: Number.isInteger(count) && count > 0 ? manySampleApps(count) : undefined,
    stepMs: step === null ? 450 : Number(step) || 0,
    consent: (prompt) => window.confirm(`${prompt.title}\n\n${prompt.body}`),
  })
  if (scenario === 'release' && params.get('update') === 'ready') backend.setUpdate({ state: 'ready', version: '0.2.0' })
  return { ipc: backend.ipc, events: backend.events }
}
