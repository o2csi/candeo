import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { UpdateCheck } from '../api/candeo'
import { forgetUpdateCheck, useUpdateCheck } from './useUpdateCheck'

const getUpdateCheck = vi.fn()
const setCheckForUpdates = vi.fn()
const latestRelease = vi.fn()
const notifyUpdate = vi.fn()

vi.mock('../api/candeo', () => ({
  getUpdateCheck: (...args: unknown[]) => getUpdateCheck(...args),
  setCheckForUpdates: (...args: unknown[]) => setCheckForUpdates(...args),
  notifyUpdate: (...args: unknown[]) => notifyUpdate(...args),
}))

vi.mock('../api/journal', () => ({ warn: vi.fn(), message: String }))

vi.mock('../api/version', async () => {
  const real = await vi.importActual<typeof import('../api/version')>('../api/version')
  return { ...real, latestRelease: (...args: unknown[]) => latestRelease(...args) }
})

const RELEASE = { version: '0.5.0', url: 'https://example.invalid/v0.5.0', inStore: false }
const HOUR = 3_600_000

/** What the Rust side answers; `latest` is built there from the repository. */
function answer(changes: Partial<UpdateCheck>): UpdateCheck {
  return {
    version: '0.4.0',
    available: true,
    store: false,
    enabled: true,
    latest: 'https://api.invalid/releases/latest',
    ...changes,
  }
}

beforeEach(() => {
  forgetUpdateCheck()
  vi.clearAllMocks()
  vi.useFakeTimers()
  const kept = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => kept.set(key, value),
  })
  notifyUpdate.mockResolvedValue(undefined)
  latestRelease.mockResolvedValue(RELEASE)
})

afterEach(() => {
  forgetUpdateCheck()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('useUpdateCheck', () => {
  it('asks nothing when the setting is off', async () => {
    getUpdateCheck.mockResolvedValue(answer({ enabled: false }))
    const { start, found } = useUpdateCheck()

    await start()

    expect(latestRelease).not.toHaveBeenCalled()
    expect(found.value).toBeNull()
  })

  it('asks nothing in a build with nowhere to ask', async () => {
    getUpdateCheck.mockResolvedValue(answer({ available: false }))
    const { start } = useUpdateCheck()

    await start()

    expect(latestRelease).not.toHaveBeenCalled()
  })

  it('asks once per window, not once per screen opened', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    const { start, found } = useUpdateCheck()

    await start()
    await start()

    expect(latestRelease).toHaveBeenCalledTimes(1)
    expect(found.value).toEqual({ state: 'newer', release: RELEASE })
  })

  it('says it could not check rather than up to date', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    latestRelease.mockRejectedValue(new Error('no network'))
    const { start, found } = useUpdateCheck()

    await start()

    expect(found.value).toEqual({ state: 'failed' })
  })

  it('the button asks even when the setting is off', async () => {
    getUpdateCheck.mockResolvedValue(answer({ enabled: false }))
    const { start, checkNow, found } = useUpdateCheck()
    await start()

    await checkNow()

    expect(latestRelease).toHaveBeenCalledTimes(1)
    expect(found.value).toEqual({ state: 'newer', release: RELEASE })
  })

  it('turning the setting on writes it and asks', async () => {
    getUpdateCheck.mockResolvedValue(answer({ enabled: false }))
    const { start, choose, status } = useUpdateCheck()
    await start()

    await choose(true)

    expect(setCheckForUpdates).toHaveBeenCalledWith(true)
    expect(status.value?.enabled).toBe(true)
    expect(latestRelease).toHaveBeenCalledTimes(1)
  })

  it('turning it off forgets what was found', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    const { start, choose, found } = useUpdateCheck()
    await start()
    expect(found.value).not.toBeNull()

    await choose(false)

    expect(setCheckForUpdates).toHaveBeenCalledWith(false)
    expect(found.value).toBeNull()
  })

  it('does not compare a version it cannot read', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    latestRelease.mockResolvedValue({ ...RELEASE, version: '0.5.0-rc.1' })
    const { start, found } = useUpdateCheck()

    await start()

    expect(found.value).toEqual({
      state: 'unreadable',
      release: { ...RELEASE, version: '0.5.0-rc.1' },
    })
    expect(notifyUpdate).not.toHaveBeenCalled()
  })

  it('announces a version once, not at every launch', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    await useUpdateCheck().start()
    expect(notifyUpdate).toHaveBeenCalledWith('0.5.0')

    forgetUpdateCheck()
    const { start, found } = useUpdateCheck()
    await start()
    expect(found.value).toEqual({ state: 'newer', release: RELEASE })
    expect(notifyUpdate).toHaveBeenCalledTimes(1)

    forgetUpdateCheck()
    latestRelease.mockResolvedValue({ ...RELEASE, version: '0.6.0' })
    await useUpdateCheck().start()
    expect(notifyUpdate).toHaveBeenLastCalledWith('0.6.0')
  })

  it('does not announce what the button just found', async () => {
    getUpdateCheck.mockResolvedValue(answer({ enabled: false }))
    const { start, checkNow } = useUpdateCheck()
    await start()
    await checkNow()
    expect(notifyUpdate).not.toHaveBeenCalled()
  })

  it('waits for the Store to have the version, in its package', async () => {
    getUpdateCheck.mockResolvedValue(answer({ store: true }))
    const { start, found } = useUpdateCheck()
    await start()
    expect(found.value).toEqual({ state: 'upToDate' })
    expect(notifyUpdate).not.toHaveBeenCalled()

    const ready = { ...RELEASE, inStore: true }
    latestRelease.mockResolvedValue(ready)
    await vi.advanceTimersByTimeAsync(24 * HOUR)
    expect(found.value).toEqual({ state: 'newer', release: ready })
    expect(notifyUpdate).toHaveBeenCalledWith('0.5.0')
  })

  it('asks again a day later, not before', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    await useUpdateCheck().start()
    await vi.advanceTimersByTimeAsync(23 * HOUR)
    expect(latestRelease).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(HOUR)
    expect(latestRelease).toHaveBeenCalledTimes(2)
  })

  it('tries again an hour after a failure, and keeps the version found', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    latestRelease.mockRejectedValueOnce(new Error('no network'))
    const { start, found } = useUpdateCheck()
    await start()
    await vi.advanceTimersByTimeAsync(HOUR)
    expect(found.value).toEqual({ state: 'newer', release: RELEASE })

    latestRelease.mockRejectedValue(new Error('no network'))
    await vi.advanceTimersByTimeAsync(24 * HOUR)
    expect(latestRelease).toHaveBeenCalledTimes(3)
    expect(found.value).toEqual({ state: 'newer', release: RELEASE })
  })

  it('turned off, drops the answer under way and never asks again', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    let reply = (_: typeof RELEASE) => {}
    latestRelease.mockReturnValue(new Promise((done) => (reply = done)))
    const { start, choose, found, asking } = useUpdateCheck()
    const first = start()
    await vi.advanceTimersByTimeAsync(0)
    expect(asking.value).toBe(true)

    await choose(false)
    reply(RELEASE)
    await first
    expect(found.value).toBeNull()
    expect(asking.value).toBe(false)
    expect(notifyUpdate).not.toHaveBeenCalled()

    await vi.advanceTimersByTimeAsync(72 * HOUR)
    expect(latestRelease).toHaveBeenCalledTimes(1)
  })
})


