import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))

import { iconBlob, ipc } from '../src/ipc'

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]
const SVG = '<svg xmlns="x"/>'
const bytesOf = async (blob: Blob) => [...new Uint8Array(await blob.arrayBuffer())]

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

  it('reads the bytes of an icon as a picture: a PNG by its first bytes, anything else as SVG', async () => {
    const key = { source: 'app-bundle', scope: 'current-user', id: 'com.example.lumavane.notes' } as const
    invoke.mockResolvedValue(Uint8Array.from(PNG).buffer)
    const png = (await ipc.appIcon(key))!
    expect(invoke.mock.calls).toEqual([['app_icon', { app: key }]])
    expect(png.type).toBe('image/png')
    expect(await bytesOf(png)).toEqual(PNG)

    const text = new TextEncoder().encode(SVG)
    invoke.mockResolvedValue(text.buffer)
    const svg = (await ipc.appIcon(key))!
    expect(svg.type).toBe('image/svg+xml')
    expect(new TextDecoder().decode(new Uint8Array(await svg.arrayBuffer()))).toBe(SVG)
  })

  it('reads the bytes whichever way the bridge hands them over, and only its own part of a larger buffer', async () => {
    expect(await bytesOf(iconBlob(Uint8Array.from(PNG))!)).toEqual(PNG)
    expect(await bytesOf(iconBlob(PNG)!)).toEqual(PNG)
    expect(iconBlob(PNG)!.type).toBe('image/png')
    const part = new Uint8Array(Uint8Array.from([9, 9, ...PNG, 9]).buffer, 2, PNG.length)
    expect(await bytesOf(iconBlob(part)!)).toEqual(PNG)
    expect(iconBlob(part)!.type).toBe('image/png')
    // The first bytes of a PNG, cut short, are no PNG.
    expect(iconBlob(PNG.slice(0, 7))!.type).toBe('image/svg+xml')
  })

  it('takes an empty answer and anything that is no bytes as "no icon"', async () => {
    for (const answer of [new ArrayBuffer(0), new Uint8Array(0), [], null, undefined, '', SVG, 7, {}, { data: PNG }, [1, 'x'], [256], [-1], [1.5]]) {
      expect(iconBlob(answer), JSON.stringify(answer)).toBeNull()
    }
    invoke.mockResolvedValue(new ArrayBuffer(0))
    await expect(ipc.appIcon({ source: 'deb', scope: 'machine', id: 'x' })).resolves.toBeNull()
    // A refusal is passed on. The icon on the screen takes it as "no icon".
    invoke.mockRejectedValue('app_icon not allowed')
    await expect(ipc.appIcon({ source: 'deb', scope: 'machine', id: 'x' })).rejects.toBe('app_icon not allowed')
  })

  it('asks for a size and for the data an application keeps by its key, and hands the answer on as it is', async () => {
    const key = { source: 'app-bundle', scope: 'current-user', id: 'com.example.lumavane.notes' } as const
    const size = { bytes: 148312774, complete: true }
    invoke.mockResolvedValue(size)
    await expect(ipc.appSize(key)).resolves.toEqual(size)
    const data = { state: 'busy', places: [], totalBytes: 0, complete: true }
    invoke.mockResolvedValue(data)
    await expect(ipc.appData(key)).resolves.toEqual(data)
    expect(invoke.mock.calls).toEqual([
      ['app_size', { app: key }],
      ['app_data', { app: key }],
    ])
    // A refusal is passed on. The window takes it as "not known" and as nothing to say.
    invoke.mockRejectedValue('app_size not allowed')
    await expect(ipc.appSize(key)).rejects.toBe('app_size not allowed')
    await expect(ipc.appData(key)).rejects.toBe('app_size not allowed')
  })

  it('has its calls in the order of the commands: the size and the data directly after the icon', () => {
    const names = Object.keys(ipc)
    expect(names.slice(names.indexOf('appDetail'), names.indexOf('appDetail') + 5)).toEqual(['appDetail', 'appIcon', 'appSize', 'appData', 'planUninstall'])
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
