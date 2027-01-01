import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { EffectEntry } from '../api/candeo'

const api = vi.hoisted(() => ({
  listEffects: vi.fn(),
  compileEffect: vi.fn(),
}))
vi.mock('../api/candeo', () => api)

const warn = vi.hoisted(() => vi.fn())
vi.mock('../api/journal', () => ({ warn, message: String }))

import { refreshLibrary, relistLibrary } from './library'

function entry(id: string, state: EffectEntry['state'], hash?: string): EffectEntry {
  return { id, name: id, kind: 'user', state, hash, modified: false, swatch: [], apiVersion: 1 }
}

beforeEach(() => {
  vi.resetAllMocks()
  api.compileEffect.mockImplementation(async (id: string) => entry(id, 'ready', 'recorded'))
})

describe('refreshLibrary', () => {
  it('compiles the stale files only, and lists what was recorded in their place', async () => {
    api.listEffects.mockResolvedValue([
      entry('Rain', 'ready', 'a'),
      entry('Wave', 'stale', 'b'),
      entry('Broken', 'broken', 'c'),
    ])

    const list = await refreshLibrary()

    expect(api.compileEffect.mock.calls).toEqual([['Wave', 'b']])
    expect(list.map((e) => `${e.id}:${e.state}`)).toEqual(['Rain:ready', 'Wave:ready', 'Broken:broken'])
  })

  it('keeps compiling the others when one file fails', async () => {
    api.listEffects.mockResolvedValue([entry('Gone', 'stale', 'a'), entry('Wave', 'stale', 'b')])
    api.compileEffect.mockRejectedValueOnce('file not found')

    const list = await refreshLibrary()

    expect(list.map((e) => `${e.id}:${e.state}`)).toEqual(['Gone:stale', 'Wave:ready'])
    expect(warn).toHaveBeenCalledWith('library', 'Gone: not compiled: file not found', 'file not found')
  })

  it('shares a pass between calls made while it runs', async () => {
    api.listEffects.mockResolvedValue([entry('Wave', 'stale', 'b')])

    const [first, second] = await Promise.all([refreshLibrary(), refreshLibrary()])

    expect(first).toBe(second)
    expect(api.listEffects).toHaveBeenCalledTimes(1)
    expect(api.compileEffect).toHaveBeenCalledTimes(1)

    await refreshLibrary()
    expect(api.listEffects).toHaveBeenCalledTimes(2)
  })

  it('lets the next call try again after a failed listing', async () => {
    api.listEffects.mockRejectedValueOnce('folder unreadable').mockResolvedValue([])

    await expect(refreshLibrary()).rejects.toBe('folder unreadable')
    await expect(refreshLibrary()).resolves.toEqual([])
  })
})

describe('relistLibrary', () => {
  it('compiles nothing', async () => {
    api.listEffects.mockResolvedValue([entry('Wave', 'stale', 'b'), entry('Tide', 'ready', 'a')])

    const list = await relistLibrary()

    expect(list.map((e) => `${e.id}:${e.state}`)).toEqual(['Wave:stale', 'Tide:ready'])
    expect(api.compileEffect).not.toHaveBeenCalled()
  })

  it('lists after a pass under way, whose own list may be older', async () => {
    let compiled = (_: EffectEntry): void => {}
    api.compileEffect.mockReturnValue(new Promise<EffectEntry>((resolve) => (compiled = resolve)))
    api.listEffects.mockResolvedValueOnce([entry('Wave', 'stale', 'b')])
    api.listEffects.mockResolvedValue([entry('Wave', 'ready', 'b'), entry('Tide', 'ready', 'a')])
    const ended: string[] = []

    const pass = refreshLibrary().then(() => ended.push('pass'))
    const added = relistLibrary().then((list) => {
      ended.push('list')
      return list
    })
    await vi.waitFor(() => expect(api.compileEffect).toHaveBeenCalled())
    compiled(entry('Wave', 'ready', 'b'))
    await pass

    expect((await added).map((e) => e.id)).toEqual(['Wave', 'Tide'])
    expect(ended).toEqual(['pass', 'list'])
  })
})
