import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))

import { ipc } from '../src/ipc'

describe('ipc', () => {
  beforeEach(() => {
    invoke.mockReset()
  })

  it('reads the state with the app_state command and passes the answer on', async () => {
    const state = { engine: { mode: 'unavailable', reason: 'no-adapter', canResetSample: false }, job: null }
    invoke.mockResolvedValue(state)
    await expect(ipc.appState()).resolves.toEqual(state)
    expect(invoke.mock.calls).toEqual([['app_state']])
  })

  it('passes a refused command on as a rejection', async () => {
    invoke.mockRejectedValue('app_state not allowed')
    await expect(ipc.appState()).rejects.toBe('app_state not allowed')
  })

  it('calls exactly the commands of the contract, which build.rs declares and the capability grants', async () => {
    const { readFileSync } = await import('node:fs')
    const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')
    invoke.mockResolvedValue(undefined)
    for (const call of Object.values(ipc)) await (call as (...args: unknown[]) => Promise<unknown>)()
    const called = invoke.mock.calls.map(([command]) => command as string)

    const contract = (JSON.parse(read('../contract/commands.json')) as { commands: string[] }).commands
    const declared = [...read('../src-tauri/build.rs').match(/COMMANDS: &\[&str\] = &\[(.*?)\];/s)![1]!.matchAll(/"(\w+)"/g)].map(
      (m) => m[1]!,
    )
    // The rest of the capability lets the window listen to events. It grants no other command.
    const permissions = JSON.parse(read('../src-tauri/capabilities/main.json')).permissions as string[]
    const granted = permissions.filter((p) => p.startsWith('allow-')).map((p) => p.replace(/^allow-/, '').replaceAll('-', '_'))
    expect(called).toEqual(contract)
    expect(declared).toEqual(contract)
    expect(granted).toEqual(contract)
    expect(permissions.filter((p) => !p.startsWith('allow-'))).toEqual(['core:event:allow-listen', 'core:event:allow-unlisten'])
  })
})
