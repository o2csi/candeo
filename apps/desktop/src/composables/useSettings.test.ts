import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ParamSpec } from '@candeo/effects-api'

import type { Settings } from '../api/candeo'
import { stubWindow } from '../test/window'

const api = vi.hoisted(() => ({
  BRIGHTNESS_DEFAULT: 255,
  getSettings: vi.fn(),
  rememberEffectParams: vi.fn(),
  setEffectParams: vi.fn(),
  setPreviewParams: vi.fn(),
  rememberEffectBindings: vi.fn(),
  setEffectBindings: vi.fn(),
  setPreviewBindings: vi.fn(),
  setBrightness: vi.fn(),
  rememberBrightness: vi.fn(),
  setDimming: vi.fn(),
  rememberDimming: vi.fn(),
  savePreset: vi.fn(),
  updatePreset: vi.fn(),
  renamePreset: vi.fn(),
  deletePreset: vi.fn(),
}))
vi.mock('../api/candeo', () => api)

const sceneApi = vi.hoisted(() => ({
  listScenes: vi.fn(),
  sceneContent: vi.fn(),
  saveScene: vi.fn(),
  exportLighting: vi.fn(),
  updateScene: vi.fn(),
  applyScene: vi.fn(),
  undoScene: vi.fn(),
}))
vi.mock('../api/scenes', () => sceneApi)

const configurationApi = vi.hoisted(() => ({ exportConfiguration: vi.fn() }))
vi.mock('../api/configuration', () => configurationApi)

const keyboard = { vid: 1, pid: 2 }
const other = { vid: 1, pid: 3 }

const specs: Record<string, ParamSpec> = {
  speed: { kind: 'number', label: 'Speed', min: 0, max: 2, default: 1 },
  color: { kind: 'color', label: 'Color', default: { r: 255, g: 0, b: 0 } },
  mode: { kind: 'choice', label: 'Mode', options: ['calm', 'wild'], default: 'calm' },
  reverse: { kind: 'boolean', label: 'Reverse', default: false },
}

const defaults = { speed: 1, color: { r: 255, g: 0, b: 0 }, mode: 'calm', reverse: false }

function settings(part: Partial<Settings> = {}): Settings {
  return {
    version: 2,
    shippedEffects: {},
    preferences: {},
    devices: [],
    activeEffects: [],
    effectParams: [],
    rules: [],
    ...part,
  }
}

/** A promise settled from outside, to hold a call in flight. */
function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: Error) => void
  const promise = new Promise<T>((yes, no) => {
    resolve = yes
    reject = no
  })
  return { promise, resolve, reject }
}

/** The module keeps its state between calls: each test starts from a fresh one. */
async function fresh(part: Partial<Settings> = {}) {
  api.getSettings.mockResolvedValue(settings(part))
  const { useSettings } = await import('./useSettings')
  const s = useSettings()
  await s.load()
  return s
}

beforeEach(() => {
  vi.resetModules()
  vi.useFakeTimers()
  stubWindow()
  for (const fn of Object.values(sceneApi)) fn.mockReset()
  for (const fn of Object.values(api)) if (typeof fn === 'function') fn.mockReset()
  api.rememberEffectParams.mockResolvedValue(undefined)
  api.setEffectParams.mockResolvedValue(undefined)
  api.setPreviewParams.mockResolvedValue(undefined)
  api.rememberEffectBindings.mockResolvedValue(undefined)
  api.setEffectBindings.mockResolvedValue(undefined)
  api.setPreviewBindings.mockResolvedValue(undefined)
  api.setBrightness.mockResolvedValue(undefined)
  api.rememberBrightness.mockResolvedValue(undefined)
  api.setDimming.mockResolvedValue(undefined)
  api.rememberDimming.mockResolvedValue(undefined)
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('values', () => {
  it('lays what is remembered over what the effect declares', async () => {
    const s = await fresh({
      effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.5 } }],
    })

    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual({ ...defaults, speed: 1.5 })
    expect(s.keptFor(keyboard, 'Wave')).toBe(true)
    expect(s.valuesFor(other, 'Wave', specs)).toEqual(defaults)
    expect(s.valuesFor(null, 'Wave', specs)).toEqual(defaults)
    expect(s.keptFor(null, 'Wave')).toBe(false)
  })

  it('falls back to the default for values that no longer fit, and drops undeclared ones', async () => {
    const s = await fresh({
      effectParams: [
        {
          ...keyboard,
          effect: 'Wave',
          // The file is edited by hand, or written for an older version of the effect.
          values: JSON.parse(
            '{"speed": "fast", "color": {"r": 1, "g": 2}, "mode": "gone", "reverse": 1, "removed": 3}',
          ),
        },
      ],
    })

    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual(defaults)
  })
})

describe('text', () => {
  const words: Record<string, ParamSpec> = {
    words: { kind: 'text', label: 'Words', maxLength: 4, default: 'hi' },
  }

  it('keeps words within their length, and falls back to the default past it', async () => {
    const s = await fresh({
      effectParams: [
        { ...keyboard, effect: 'Ticker', values: { words: 'abcd' } },
        { ...other, effect: 'Ticker', values: { words: 'abcde' } },
      ],
    })

    expect(s.valuesFor(keyboard, 'Ticker', words)).toEqual({ words: 'abcd' })
    expect(s.valuesFor(other, 'Ticker', words)).toEqual({ words: 'hi' })
  })

  it('takes 64 characters unless the effect says, and never more than 256', async () => {
    const { textLimit } = await import('./useSettings')
    expect(textLimit({})).toBe(64)
    expect(textLimit({ maxLength: 10 })).toBe(10)
    expect(textLimit({ maxLength: 1000 })).toBe(256)
    expect(textLimit({ maxLength: 0 })).toBe(64)
  })
})

describe('adjust', () => {
  it('leaves the device alone when the effect is only previewed', async () => {
    const s = await fresh()

    const values = s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)

    expect(values).toEqual({ ...defaults, speed: 1.5 })
    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual(values)
    await vi.runAllTimersAsync()
    expect(api.setEffectParams).not.toHaveBeenCalled()
    // Still remembered for the pair: it applies at the next start.
    expect(api.rememberEffectParams).toHaveBeenCalledWith(keyboard, 'Wave', { speed: 1.5 })
  })

  it('sends every value to the loop running the effect', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'mode', 'wild', true)

    expect(api.setEffectParams).toHaveBeenCalledWith(keyboard, { ...defaults, mode: 'wild' })
  })

  it('sends at most once per 40 ms, and the last move always goes out', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, true)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.2, true)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.3, true)
    expect(api.setEffectParams).toHaveBeenCalledTimes(1)

    await vi.advanceTimersByTimeAsync(40)

    expect(api.setEffectParams.mock.calls.map(([, p]) => p.speed)).toEqual([1.1, 1.3])
  })

  it('does not send while the previous update is still in flight', async () => {
    const s = await fresh()
    const flight = deferred<void>()
    api.setEffectParams.mockReturnValueOnce(flight.promise)

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, true)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.2, true)
    await vi.advanceTimersByTimeAsync(200)
    expect(api.setEffectParams).toHaveBeenCalledTimes(1)

    flight.resolve()
    await vi.advanceTimersByTimeAsync(0)
    expect(api.setEffectParams).toHaveBeenLastCalledWith(keyboard, { ...defaults, speed: 1.2 })
  })

  it('keeps one sender per loop', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, true)
    s.adjust(other, 'Wave', specs, 'speed', 1.2, true)

    expect(api.setEffectParams).toHaveBeenCalledTimes(2)
  })

  it('writes only what differs from the declaration, once the control rests', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    s.adjust(keyboard, 'Wave', specs, 'reverse', true, false)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1, false)
    await vi.advanceTimersByTimeAsync(599)
    expect(api.rememberEffectParams).not.toHaveBeenCalled()

    await vi.advanceTimersByTimeAsync(1)
    expect(api.rememberEffectParams).toHaveBeenCalledTimes(1)
    expect(api.rememberEffectParams).toHaveBeenCalledWith(keyboard, 'Wave', { reverse: true })
  })

  it('says what failed, until the next attempt', async () => {
    const s = await fresh()
    api.setEffectParams.mockRejectedValueOnce('device unplugged')

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, true)
    await vi.advanceTimersByTimeAsync(0)
    expect(s.error.value).toBe('device unplugged')

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.2, false)
    expect(s.error.value).toBeNull()
  })
})

describe('adjustPreview', () => {
  it('goes to the preview loop, at the same pace, and never to disk', async () => {
    const s = await fresh()

    s.adjustPreview({ speed: 1.1 })
    s.adjustPreview({ speed: 1.2 })
    await vi.runAllTimersAsync()

    expect(api.setPreviewParams.mock.calls).toEqual([[{ speed: 1.1 }], [{ speed: 1.2 }]])
    expect(api.rememberEffectParams).not.toHaveBeenCalled()
  })
})

describe('settle', () => {
  it('writes at the end of the gesture, without waiting for the rest', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    s.settle(keyboard, 'Wave')

    expect(api.rememberEffectParams).toHaveBeenCalledWith(keyboard, 'Wave', { speed: 1.5 })
    await vi.runAllTimersAsync()
    expect(api.rememberEffectParams).toHaveBeenCalledTimes(1)
  })

  it('writes gestures repeated within 250 ms once, with the last state', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, false)
    s.settle(keyboard, 'Wave')
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.2, false)
    s.settle(keyboard, 'Wave')
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.3, false)
    s.settle(keyboard, 'Wave')
    expect(api.rememberEffectParams).toHaveBeenCalledTimes(1)

    await vi.runAllTimersAsync()
    expect(api.rememberEffectParams.mock.calls.map(([, , v]) => v.speed)).toEqual([1.1, 1.3])
  })

  it('flush writes everything pending', async () => {
    const s = await fresh()

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, false)
    s.adjust(other, 'Rain', specs, 'speed', 1.2, false)
    s.flush()

    expect(api.rememberEffectParams).toHaveBeenCalledTimes(2)
  })
})

describe('reload', () => {
  const onDisk = { effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.2 } }] }

  it('keeps a value the window has not written yet', async () => {
    const s = await fresh(onDisk)

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.8, false)
    await s.reload()

    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(1.8)
  })

  it('keeps a value whose write is on its way', async () => {
    const s = await fresh(onDisk)
    api.rememberEffectParams.mockReturnValueOnce(deferred<void>().promise)

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.8, false)
    s.settle(keyboard, 'Wave')
    await s.reload()

    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(1.8)
  })

  it('takes the file once the write landed', async () => {
    const s = await fresh(onDisk)

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.8, false)
    s.settle(keyboard, 'Wave')
    await vi.advanceTimersByTimeAsync(0)
    api.getSettings.mockResolvedValue(
      settings({ effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 0.4 } }] }),
    )
    await s.reload()

    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(0.4)
  })

  it('ignores an older read that comes back last', async () => {
    const s = await fresh()
    const older = deferred<Settings>()
    const newer = deferred<Settings>()
    api.getSettings.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise)

    const first = s.reload()
    const second = s.reload()
    newer.resolve(settings({ effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.5 } }] }))
    await second
    older.resolve(settings({ effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 0.2 } }] }))
    await first

    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(1.5)
  })

  it('reads once for screens that load together, and not again after', async () => {
    const s = await fresh()

    await Promise.all([s.load(), s.load()])

    expect(api.getSettings).toHaveBeenCalledTimes(1)
  })

  it('reads again after a failed read', async () => {
    api.getSettings.mockRejectedValueOnce('settings.json unreadable')
    const { useSettings } = await import('./useSettings')
    const s = useSettings()

    await s.load()
    expect(s.error.value).toBe('settings.json unreadable')

    api.getSettings.mockResolvedValue(settings())
    await s.load()
    expect(api.getSettings).toHaveBeenCalledTimes(2)
  })
})

describe('bindings', () => {
  it('reads the bindings kept for the pair, declared parameters only', async () => {
    const s = await fresh({
      effectParams: [
        {
          ...keyboard,
          effect: 'Wave',
          values: {},
          bindings: { color: 'signal:status', removed: 'signal:status' },
        },
      ],
    })

    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual({ color: 'signal:status' })
    expect(s.keptFor(keyboard, 'Wave')).toBe(true)
    expect(s.bindingsFor(other, 'Wave', specs)).toEqual({})
    expect(s.bindingsFor(null, 'Wave', specs)).toEqual({})
    expect([...s.referencedEffects.value]).toEqual(['Wave'])
  })

  it('binds one parameter at a time, and writes every binding at once', async () => {
    const s = await fresh({
      effectParams: [{ ...keyboard, effect: 'Wave', values: {}, bindings: { color: 'signal:status' } }],
    })

    const bindings = s.bind(keyboard, 'Wave', specs, 'speed', 'signal:volume', false)

    const both = { color: 'signal:status', speed: 'signal:volume' }
    expect(bindings).toEqual(both)
    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual(both)
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(keyboard, 'Wave', both)
    // Values are not rewritten for a binding: the parameter keeps its own.
    await vi.runAllTimersAsync()
    expect(api.rememberEffectParams).not.toHaveBeenCalled()
  })

  it('gives a parameter its value back, and writes the empty table', async () => {
    const s = await fresh({
      effectParams: [{ ...keyboard, effect: 'Wave', values: {}, bindings: { color: 'signal:status' } }],
    })

    expect(s.bind(keyboard, 'Wave', specs, 'color', null, false)).toEqual({})
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(keyboard, 'Wave', {})
    expect(s.keptFor(keyboard, 'Wave')).toBe(false)
  })

  it('sends the bindings live only to the loop running the effect', async () => {
    const s = await fresh()

    s.bind(keyboard, 'Wave', specs, 'color', 'signal:status', false)
    expect(api.setEffectBindings).not.toHaveBeenCalled()

    s.bind(keyboard, 'Wave', specs, 'speed', 'signal:volume', true)
    expect(api.setEffectBindings).toHaveBeenCalledWith(keyboard, {
      color: 'signal:status',
      speed: 'signal:volume',
    })
    expect(api.setPreviewBindings).not.toHaveBeenCalled()
  })

  it('keeps nothing for a parameter the effect does not declare', async () => {
    const s = await fresh()

    expect(s.bind(keyboard, 'Wave', specs, 'removed', 'signal:status', true)).toEqual({})
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(keyboard, 'Wave', {})
  })

  it('gives the preview its bindings, and never writes them', async () => {
    const s = await fresh()

    s.bindPreview({ color: 'signal:status' })

    expect(api.setPreviewBindings).toHaveBeenCalledWith({ color: 'signal:status' })
    expect(api.rememberEffectBindings).not.toHaveBeenCalled()
  })

  it('says why a binding was refused', async () => {
    const s = await fresh()
    api.rememberEffectBindings.mockRejectedValueOnce('binding refused')

    s.bind(keyboard, 'Wave', specs, 'color', 'signal:status', false)
    await vi.advanceTimersByTimeAsync(0)

    expect(s.error.value).toBe('binding refused')
  })

  it('keeps a binding whose write is on its way when the file is read again', async () => {
    const s = await fresh()
    const flight = deferred<void>()
    api.rememberEffectBindings.mockReturnValueOnce(flight.promise)

    s.bind(keyboard, 'Wave', specs, 'color', 'signal:status', false)
    await s.reload()
    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual({ color: 'signal:status' })

    flight.resolve()
    await vi.advanceTimersByTimeAsync(0)
    api.getSettings.mockResolvedValue(
      settings({
        effectParams: [{ ...keyboard, effect: 'Wave', values: {}, bindings: { speed: 'signal:volume' } }],
      }),
    )
    await s.reload()
    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual({ speed: 'signal:volume' })
  })

  it('forgets bindings with the effect, and with everything', async () => {
    const withBindings: Partial<Settings> = {
      effectParams: [
        { ...keyboard, effect: 'Wave', values: {}, bindings: { color: 'signal:status' } },
        { ...keyboard, effect: 'Rain', values: {}, bindings: { speed: 'signal:volume' } },
      ],
    }
    const s = await fresh(withBindings)

    s.dropEffect('Wave')
    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual({})
    expect(s.bindingsFor(keyboard, 'Rain', specs)).toEqual({ speed: 'signal:volume' })

    s.dropAll()
    expect(s.bindingsFor(keyboard, 'Rain', specs)).toEqual({})
    expect(api.rememberEffectBindings).not.toHaveBeenCalled()
  })
})

describe('forget', () => {
  it('writes an empty table at once and hands back the declared values', async () => {
    const s = await fresh({
      effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.5 } }],
    })

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.7, false)
    s.settle(keyboard, 'Wave')
    const values = s.forget(keyboard, 'Wave', specs, false)

    expect(values).toEqual(defaults)
    expect(api.rememberEffectParams).toHaveBeenLastCalledWith(keyboard, 'Wave', {})
    expect(s.keptFor(keyboard, 'Wave')).toBe(false)
    expect(api.setEffectParams).not.toHaveBeenCalled()
  })

  it('resets the loop only when the effect runs on the device', async () => {
    const s = await fresh()

    s.forget(keyboard, 'Wave', specs, true)

    expect(api.setEffectParams).toHaveBeenCalledWith(keyboard, defaults)
    expect(api.setEffectBindings).toHaveBeenCalledWith(keyboard, {})
  })

  it('unbinds every parameter too, on disk and in the loop', async () => {
    const s = await fresh({
      effectParams: [
        { ...keyboard, effect: 'Wave', values: { speed: 1.5 }, bindings: { color: 'signal:status' } },
      ],
    })

    s.forget(keyboard, 'Wave', specs, false)

    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual({})
    expect(s.keptFor(keyboard, 'Wave')).toBe(false)
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(keyboard, 'Wave', {})
    expect(api.setEffectBindings).not.toHaveBeenCalled()
  })
})

describe('dropEffect', () => {
  it('cancels the pending writes of that effect only, and forgets it everywhere', async () => {
    const s = await fresh({ activeEffects: [{ ...keyboard, effect: 'Wave' }] })

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, false)
    s.adjust(other, 'Wave', specs, 'speed', 1.2, false)
    s.adjust(keyboard, 'Rain', specs, 'speed', 1.3, false)
    s.dropEffect('Wave')
    await vi.runAllTimersAsync()

    expect(api.rememberEffectParams.mock.calls).toEqual([[keyboard, 'Rain', { speed: 1.3 }]])
    expect(s.lastAppliedOn(keyboard)).toBeNull()
    expect([...s.referencedEffects.value]).toEqual(['Rain'])
  })
})

describe('dropAll', () => {
  it('forgets settings, applied effects and brightness, and writes nothing back', async () => {
    const s = await fresh({
      devices: [{ ...keyboard, state: 'adopted', brightness: 80 }],
      activeEffects: [{ ...keyboard, effect: 'Wave' }],
    })

    s.adjust(keyboard, 'Wave', specs, 'speed', 1.1, false)
    s.dropAll()
    await vi.runAllTimersAsync()

    expect(api.rememberEffectParams).not.toHaveBeenCalled()
    expect(s.keptFor(keyboard, 'Wave')).toBe(false)
    expect(s.lastAppliedOn(keyboard)).toBeNull()
    expect(s.brightnessOf(keyboard)).toBe(255)
  })
})

describe('brightness', () => {
  it('reads each device level, the default when none is kept', async () => {
    const s = await fresh({ devices: [{ ...keyboard, state: 'adopted', brightness: 80 }] })

    expect(s.brightnessOf(keyboard)).toBe(80)
    expect(s.brightnessOf(other)).toBe(255)
    expect(s.brightnessOf(null)).toBe(255)
  })

  it('sends every move and writes only at the end of the gesture', async () => {
    const s = await fresh()

    s.setBrightness(keyboard, 120, false)
    s.setBrightness(keyboard, 100, true)

    expect(api.setBrightness.mock.calls).toEqual([
      [keyboard, 120],
      [keyboard, 100],
    ])
    expect(api.rememberBrightness.mock.calls).toEqual([[keyboard, 100]])
    expect(s.brightnessOf(keyboard)).toBe(100)
  })

  it('remembers the level even when the device cannot be written', async () => {
    const s = await fresh()
    api.setBrightness.mockRejectedValueOnce('device not open')

    s.setBrightness(keyboard, 100, true)
    await vi.advanceTimersByTimeAsync(0)

    expect(s.brightnessOf(keyboard)).toBe(100)
    expect(api.rememberBrightness).toHaveBeenCalledWith(keyboard, 100)
    expect(s.error.value).toBe('device not open')
  })
})

describe('presets', () => {
  const slow = { effect: 'Wave', name: 'Slow', values: { ...defaults, speed: 0.4 } }
  const red = {
    effect: 'Wave',
    name: 'Red storm',
    values: { ...defaults, speed: 2, mode: 'wild' },
    bindings: { reverse: 'signal:alarm' },
  }
  const drizzle = { effect: 'Rain', name: 'Drizzle', values: { speed: 0.2 } }

  it('reads each effect’s presets in their order', async () => {
    const s = await fresh({ presets: [slow, drizzle, red] })

    expect(s.presetsOf('Wave')).toEqual([slow, red])
    expect(s.presetsOf('Rain')).toEqual([drizzle])
    expect(s.presetsOf('Clock')).toEqual([])
  })

  it('reads a file without presets as none', async () => {
    const s = await fresh()
    expect(s.presetsOf('Wave')).toEqual([])
  })

  it('installs the list each command answers with', async () => {
    const s = await fresh({ presets: [slow] })
    api.savePreset.mockResolvedValue([slow, red])
    api.renamePreset.mockResolvedValue([{ ...slow, name: 'Calm' }, red])
    api.deletePreset.mockResolvedValue([red])

    await s.savePreset('Wave', 'Red storm', red.values, red.bindings)
    expect(api.savePreset).toHaveBeenCalledWith('Wave', 'Red storm', red.values, red.bindings)
    expect(s.presetsOf('Wave')).toEqual([slow, red])

    await s.renamePreset('Wave', 'Slow', 'Calm')
    expect(s.presetsOf('Wave').map((p) => p.name)).toEqual(['Calm', 'Red storm'])

    await s.deletePreset('Wave', 'Calm')
    expect(s.presetsOf('Wave')).toEqual([red])
  })

  it('leaves the list as it was when Rust refuses, for the caller to say why', async () => {
    const s = await fresh({ presets: [slow] })
    api.savePreset.mockRejectedValue({ code: 'presetExists', params: { name: 'slow' } })

    await expect(s.savePreset('Wave', 'slow', defaults, {})).rejects.toEqual({
      code: 'presetExists',
      params: { name: 'slow' },
    })
    expect(s.presetsOf('Wave')).toEqual([slow])
    expect(s.error.value).toBeNull()
  })

  it('updates with the settings given', async () => {
    const s = await fresh({ presets: [slow] })
    const faster = { ...slow, values: { ...defaults, speed: 1.6 } }
    api.updatePreset.mockResolvedValue([faster])

    await s.updatePreset('Wave', 'Slow', faster.values, {})

    expect(api.updatePreset).toHaveBeenCalledWith('Wave', 'Slow', faster.values, {})
    expect(s.presetsOf('Wave')).toEqual([faster])
  })

  it('does not let a read that left before a command put back the old list', async () => {
    const s = await fresh({ presets: [slow] })
    const stale = deferred<Settings>()
    api.getSettings.mockReturnValueOnce(stale.promise)
    api.savePreset.mockResolvedValue([slow, red])

    const reading = s.reload()
    await s.savePreset('Wave', 'Red storm', red.values, red.bindings)
    stale.resolve(settings({ presets: [slow] }))
    await reading

    expect(s.presetsOf('Wave')).toEqual([slow, red])
  })

  it('picking one replaces the values and bindings on the target, written at once', async () => {
    const s = await fresh({
      effectParams: [
        { ...keyboard, effect: 'Wave', values: { speed: 1.5 }, bindings: { color: 'signal:status' } },
      ],
    })

    const taken = s.replace(keyboard, 'Wave', specs, red.values, red.bindings, false)

    expect(taken).toEqual({ values: red.values, bindings: red.bindings })
    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual(red.values)
    expect(s.bindingsFor(keyboard, 'Wave', specs)).toEqual(red.bindings)
    // Only what departs from the declaration goes to disk, as for a slider.
    expect(api.rememberEffectParams).toHaveBeenCalledWith(keyboard, 'Wave', {
      speed: 2,
      mode: 'wild',
    })
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(keyboard, 'Wave', red.bindings)
    expect(api.setEffectParams).not.toHaveBeenCalled()
    expect(api.setEffectBindings).not.toHaveBeenCalled()
    expect(s.valuesFor(other, 'Wave', specs), 'another device keeps its own').toEqual(defaults)
  })

  it('picking one reaches the loop only when the effect runs there', async () => {
    const s = await fresh()

    s.replace(keyboard, 'Wave', specs, red.values, red.bindings, true)

    expect(api.setEffectParams).toHaveBeenCalledWith(keyboard, red.values)
    expect(api.setEffectBindings).toHaveBeenCalledWith(keyboard, red.bindings)
  })

  it('picking one on a region writes the region’s settings', async () => {
    const s = await fresh()
    const lid = { ...keyboard, region: 'lid' }

    s.replace(lid, 'Wave', specs, slow.values, {}, false)

    expect(api.rememberEffectParams).toHaveBeenCalledWith(lid, 'Wave', { speed: 0.4 })
    expect(s.valuesFor(lid, 'Wave', specs).speed).toBe(0.4)
    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(1)
  })

  it('goes with its effect, and with everything', async () => {
    const s = await fresh({ presets: [slow, drizzle] })

    expect([...s.referencedEffects.value].sort()).toEqual(['Rain', 'Wave'])
    s.dropEffect('Wave')
    expect(s.presetsOf('Wave')).toEqual([])
    expect(s.presetsOf('Rain')).toEqual([drizzle])

    s.dropAll()
    expect(s.presetsOf('Rain')).toEqual([])
  })
})

describe('referencedEffects', () => {
  it('names every effect applied or tuned on any device', async () => {
    const s = await fresh({
      activeEffects: [{ ...keyboard, effect: 'Radial wave' }],
      effectParams: [
        { ...keyboard, effect: 'Rain', values: { speed: 1.5 } },
        { ...other, effect: 'Radial wave', values: { speed: 0.5 } },
      ],
    })

    expect([...s.referencedEffects.value].sort()).toEqual(['Radial wave', 'Rain'])
  })
})

describe('regions', () => {
  const lid = { ...keyboard, region: 'lid' }
  const base = { ...keyboard, region: 'base' }
  const split: Partial<Settings> = {
    devices: [{ ...keyboard, state: 'adopted', brightness: 80, dimming: { source: 'sound:beat', floor: 20 } }],
    activeEffects: [{ ...keyboard, effect: 'Wave' }],
    effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.5 } }],
    splitDevices: [
      {
        ...keyboard,
        regions: [
          { region: 'lid', effect: 'Wave', dimming: { source: 'system:cpuTemp', floor: 30 } },
          { region: 'base' },
        ],
        effectParams: [
          { region: 'lid', effect: 'Wave', values: { speed: 0.5 }, bindings: { color: 'signal:status' } },
        ],
      },
    ],
  }

  it('reads each region apart from its device, whose own records stay', async () => {
    const s = await fresh(split)

    expect(s.valuesFor(lid, 'Wave', specs)).toEqual({ ...defaults, speed: 0.5 })
    expect(s.bindingsFor(lid, 'Wave', specs)).toEqual({ color: 'signal:status' })
    expect(s.lastAppliedOn(lid)).toBe('Wave')
    expect(s.dimmingOf(lid)).toEqual({ source: 'system:cpuTemp', floor: 30 })

    // A region whose record holds nothing runs nothing, follows nothing.
    expect(s.valuesFor(base, 'Wave', specs)).toEqual(defaults)
    expect(s.lastAppliedOn(base)).toBeNull()
    expect(s.dimmingOf(base)).toBeNull()

    // What making the device whole gives back.
    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual({ ...defaults, speed: 1.5 })
    expect(s.lastAppliedOn(keyboard)).toBe('Wave')
    expect(s.dimmingOf(keyboard)).toEqual({ source: 'sound:beat', floor: 20 })
    // The brightness stays the device's.
    expect(s.brightnessOf(lid)).toBe(80)
  })

  it('reads a file written before regions as it did', async () => {
    const s = await fresh({ effectParams: [{ ...keyboard, effect: 'Wave', values: { speed: 1.5 } }] })

    expect(s.valuesFor(lid, 'Wave', specs)).toEqual(defaults)
    expect(s.valuesFor(keyboard, 'Wave', specs)).toEqual({ ...defaults, speed: 1.5 })
  })

  it('writes a region setting for the region, and sends it to its part alone', async () => {
    const s = await fresh(split)

    s.adjust(lid, 'Wave', specs, 'speed', 0.8, true)
    s.settle(lid, 'Wave')
    s.adjust(base, 'Wave', specs, 'speed', 1.2, true)

    expect(api.setEffectParams.mock.calls).toEqual([
      [lid, { ...defaults, speed: 0.8 }],
      [base, { ...defaults, speed: 1.2 }],
    ])
    expect(api.rememberEffectParams).toHaveBeenCalledWith(lid, 'Wave', { speed: 0.8 })
    expect(s.valuesFor(keyboard, 'Wave', specs).speed).toBe(1.5)
    expect(s.keptFor(base, 'Wave')).toBe(true)
  })

  it('binds and forgets per region', async () => {
    const s = await fresh(split)

    s.bind(base, 'Wave', specs, 'speed', 'sound:volume', false)
    expect(api.rememberEffectBindings).toHaveBeenCalledWith(base, 'Wave', { speed: 'sound:volume' })
    expect(s.bindingsFor(lid, 'Wave', specs)).toEqual({ color: 'signal:status' })

    s.forget(lid, 'Wave', specs, false)
    expect(api.rememberEffectParams).toHaveBeenLastCalledWith(lid, 'Wave', {})
    expect(s.keptFor(lid, 'Wave')).toBe(false)
    expect(s.keptFor(keyboard, 'Wave')).toBe(true)
  })

  it('makes a region follow its own source', async () => {
    const s = await fresh(split)

    s.setDimming(base, { source: 'sound:volume', floor: 10 }, true)

    expect(api.setDimming).toHaveBeenCalledWith(base, { source: 'sound:volume', floor: 10 })
    expect(api.rememberDimming).toHaveBeenCalledWith(base, { source: 'sound:volume', floor: 10 })
    expect(s.dimmingOf(base)).toEqual({ source: 'sound:volume', floor: 10 })
    expect(s.dimmingOf(lid)).toEqual({ source: 'system:cpuTemp', floor: 30 })
  })

  it('forgets a deleted effect on the regions too', async () => {
    const s = await fresh(split)

    expect([...s.referencedEffects.value]).toEqual(['Wave'])
    s.dropEffect('Wave')

    expect(s.lastAppliedOn(lid)).toBeNull()
    expect(s.keptFor(lid, 'Wave')).toBe(false)
  })
})

describe('layers', () => {
  const eq = { id: 'a', effect: 'Equalizer', mask: { group: 'numberRow' } }
  const red = { id: 'b', effect: 'Fixed colour', blend: 'cover' as const }
  const lidRegion = { ...keyboard, region: 'lid' }

  it('reads each target’s stack, a region’s apart from its device’s', async () => {
    const s = await fresh({
      layers: [
        { ...keyboard, stack: [eq, red] },
        { ...lidRegion, stack: [red] },
      ],
      savedLayers: [{ name: 'CI on Escape', effect: 'Breathing', mask: { group: 'escape' } }],
      savedMasks: [{ id: 'k1', name: 'Game keys', keys: ['11'] }],
    })

    expect(s.stackOf(keyboard)).toEqual([eq, red])
    expect(s.stackOf(lidRegion)).toEqual([red])
    expect(s.stackOf(other)).toEqual([])
    expect(s.stackOf(null)).toEqual([])
    expect(s.savedLayers.value.map((l) => l.name)).toEqual(['CI on Escape'])
    expect(s.savedMasks.value.map((m) => m.id)).toEqual(['k1'])
  })

  it('keeps a stack the window installed over a read that left before it', async () => {
    const s = await fresh({ layers: [{ ...keyboard, stack: [eq] }] })

    let land!: (v: Settings) => void
    api.getSettings.mockReturnValueOnce(new Promise<Settings>((r) => (land = r)))
    const reading = s.reload()
    s.installStack(keyboard, [eq, red])
    land(settings({ layers: [{ ...keyboard, stack: [eq] }] }))
    await reading

    expect(s.stackOf(keyboard)).toEqual([eq, red])

    // A read leaving after it takes the file as it is.
    api.getSettings.mockResolvedValueOnce(settings({ layers: [{ ...keyboard, stack: [red] }] }))
    await s.reload()
    expect(s.stackOf(keyboard)).toEqual([red])
  })

  it('drops a target’s record once its last layer goes', async () => {
    const s = await fresh({ layers: [{ ...keyboard, stack: [eq] }] })
    s.installStack(keyboard, [])
    expect(s.stacks.value).toEqual([])
  })

  it('forgets every layer and saved list on a reset', async () => {
    const s = await fresh({
      layers: [{ ...keyboard, stack: [eq] }],
      savedMasks: [{ id: 'k1', name: 'Game keys', keys: ['11'] }],
    })
    s.dropAll()
    expect(s.stackOf(keyboard)).toEqual([])
    expect(s.savedMasks.value).toEqual([])
  })
})

describe('sendLive', () => {
  it('keeps the pace of settings for a layer’s look, the last value always sent', async () => {
    const { sendLive } = await import('./useSettings')
    const send = vi.fn().mockResolvedValue(undefined)

    for (const opacity of [10, 20, 30]) sendLive('look:test', send, { opacity })
    await vi.advanceTimersByTimeAsync(0)
    expect(send.mock.calls).toEqual([[{ opacity: 10 }]])

    await vi.advanceTimersByTimeAsync(40)
    expect(send.mock.calls).toEqual([[{ opacity: 10 }], [{ opacity: 30 }]])
  })
})

describe('the configuration', () => {
  it('is exported once what was moved is written, on every device', async () => {
    const given = { file: 'Candeo configuration.candeo.json', leftOut: [] }
    configurationApi.exportConfiguration.mockResolvedValue(given)
    const s = await fresh()
    const { writing } = await import('./useSettings')
    const [value, layer] = [deferred<void>(), deferred<void>()]
    api.rememberEffectParams.mockReturnValue(value.promise)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    void writing({ ...other, region: 'lid' }, layer.promise)

    const done = s.exportConfiguration()
    await vi.advanceTimersByTimeAsync(0)
    // Without waiting for the slider to rest.
    expect(api.rememberEffectParams.mock.calls).toEqual([[keyboard, 'Wave', { speed: 1.5 }]])
    value.resolve()
    await vi.advanceTimersByTimeAsync(0)
    expect(configurationApi.exportConfiguration).not.toHaveBeenCalled()
    layer.resolve()
    expect(await done).toEqual(given)
  })

  it('is not exported when something moved could not be written', async () => {
    configurationApi.exportConfiguration.mockClear()
    const s = await fresh()
    api.rememberEffectParams.mockRejectedValue(new Error('refused'))
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    await expect(s.exportConfiguration()).rejects.toThrow('refused')
    expect(configurationApi.exportConfiguration).not.toHaveBeenCalled()
  })
})

describe('scenes', () => {
  const calm = { name: 'Calm', effect: 'Wave', layers: 0 }

  /** Everything that reads or replaces the lighting kept for a device. */
  const commands = ['save', 'update', 'apply', 'share'] as const

  async function ready() {
    sceneApi.saveScene.mockResolvedValue({ scenes: [calm], leftOut: [] })
    sceneApi.exportLighting.mockResolvedValue({ name: 'Wave', file: 'Wave.candeo.json', leftOut: [] })
    sceneApi.updateScene.mockResolvedValue({ scenes: [calm], leftOut: [] })
    sceneApi.applyScene.mockResolvedValue({ application: 1, name: 'Calm', device: keyboard })
    const s = await fresh()
    const { writing } = await import('./useSettings')
    const run = {
      save: () => s.saveScene('Calm', keyboard),
      update: () => s.updateScene('Calm', keyboard),
      apply: () => s.applyScene('Calm', keyboard),
      share: () => s.exportLighting(keyboard),
    }
    const called = {
      save: sceneApi.saveScene,
      update: sceneApi.updateScene,
      apply: sceneApi.applyScene,
      share: sceneApi.exportLighting,
    }
    return { s, writing, run, called }
  }

  const tick = () => vi.advanceTimersByTimeAsync(0)

  it.each(commands)('%s waits for a value of the base to be written', async (command) => {
    const { s, run, called } = await ready()
    const write = deferred<void>()
    api.rememberEffectParams.mockReturnValue(write.promise)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)

    const done = run[command]()
    await tick()
    // Without waiting for the slider to rest.
    expect(api.rememberEffectParams.mock.calls).toEqual([[keyboard, 'Wave', { speed: 1.5 }]])
    expect(called[command]).not.toHaveBeenCalled()
    write.resolve()
    await done
    expect(called[command]).toHaveBeenCalledExactlyOnceWith(
      ...(command === 'share' ? [keyboard] : ['Calm', keyboard]),
    )
  })

  it.each(commands)('%s waits for a binding of the base', async (command) => {
    const { s, run, called } = await ready()
    const write = deferred<void>()
    api.rememberEffectBindings.mockReturnValue(write.promise)
    s.bind(keyboard, 'Wave', specs, 'color', 'signal:x', false)

    const done = run[command]()
    await tick()
    expect(called[command]).not.toHaveBeenCalled()
    write.resolve()
    await done
    expect(called[command]).toHaveBeenCalledTimes(1)
  })

  // A layer's values, its bindings and its look: the view hands each to `writing`.
  it.each(commands)('%s waits for a layer, on any region of the device alone', async (command) => {
    const { writing, run, called } = await ready()
    const write = deferred<void>()
    void writing({ ...keyboard, region: 'lid' }, write.promise)
    void writing(other, new Promise(() => {}))
    writing(other, Promise.reject(new Error('elsewhere'))).catch(() => {})

    const done = run[command]()
    await tick()
    expect(called[command]).not.toHaveBeenCalled()
    write.resolve()
    await done
    expect(called[command]).toHaveBeenCalledTimes(1)
  })

  it.each(commands)('%s gives up when a write failed', async (command) => {
    const { s, run, called } = await ready()
    api.rememberEffectParams.mockRejectedValue(new Error('disk full'))
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    await expect(run[command]()).rejects.toThrow('disk full')
    expect(called[command]).not.toHaveBeenCalled()
  })

  it.each(commands)('%s gives up when a layer could not be written', async (command) => {
    const { writing, run, called } = await ready()
    const write = deferred<void>()
    writing(keyboard, write.promise).catch(() => {})
    const done = run[command]()
    write.reject(new Error('disk full'))
    await expect(done).rejects.toThrow('disk full')
    expect(called[command]).not.toHaveBeenCalled()
  })

  it('gives up only once nothing is on its way any more', async () => {
    const { s, writing, run } = await ready()
    const sent = deferred<void>()
    api.setEffectBindings.mockReturnValue(sent.promise)
    s.bind(keyboard, 'Wave', specs, 'color', 'signal:x', true)
    writing(keyboard, Promise.reject(new Error('disk full'))).catch(() => {})
    const over = vi.fn()
    const done = run.apply().catch(over)
    await tick()
    expect(over).not.toHaveBeenCalled()
    sent.resolve()
    await done
    expect(over).toHaveBeenCalledWith(new Error('disk full'))
  })

  it('waits for a binding on its way to the engine, and lets no tab be opened meanwhile', async () => {
    const { s, run, called } = await ready()
    const { replacing } = await import('./useSettings')
    const sent = deferred<void>()
    api.setEffectBindings.mockReturnValue(sent.promise)
    s.bind(keyboard, 'Wave', specs, 'color', 'signal:x', true)
    const done = run.apply()
    await tick()
    expect(called.apply).not.toHaveBeenCalled()
    expect(replacing.value).toBe(true)
    sent.resolve()
    await done
    expect(called.apply).toHaveBeenCalledTimes(1)
    expect(replacing.value).toBe(false)

    sceneApi.applyScene.mockRejectedValue(new Error('no'))
    await expect(run.apply()).rejects.toThrow('no')
    expect(replacing.value).toBe(false)
  })

  it('writes what was moved on another region before applying', async () => {
    const { s } = await ready()
    const lid = { ...keyboard, region: 'lid' }
    const order: string[] = []
    api.rememberEffectParams.mockImplementation(async (t: { region: string }, _: string, p: { speed: number }) => void order.push(`${t.region} ${p.speed}`))
    sceneApi.applyScene.mockImplementation(async () => void order.push('apply'))
    s.adjust({ ...keyboard, region: 'base' }, 'Wave', specs, 'speed', 1.5, false)
    await s.applyScene('Calm', lid)
    expect(order).toEqual(['base 1.5', 'apply'])
  })

  it('sends nothing to the engine after applying', async () => {
    const { s } = await ready()
    const order: unknown[] = []
    api.setEffectParams.mockImplementation(async (_: unknown, p: { speed: number }) => void order.push(p.speed))
    sceneApi.applyScene.mockImplementation(async () => void order.push('apply'))
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.2, true)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, true)
    await s.applyScene('Calm', keyboard)
    await vi.advanceTimersByTimeAsync(1000)
    expect(order).toEqual([1.2, 1.5, 'apply'])
    expect(api.rememberEffectParams).toHaveBeenCalledTimes(1)
  })

  it('applies to the target of the click', async () => {
    const { s } = await ready()
    const write = deferred<void>()
    api.rememberEffectParams.mockReturnValue(write.promise)
    s.adjust(keyboard, 'Wave', specs, 'speed', 1.5, false)
    const selected = { ...keyboard, region: 'lid' }
    const done = s.applyScene('Calm', selected)
    Object.assign(selected, other, { region: 'base' })
    write.resolve()
    await done
    expect(sceneApi.applyScene).toHaveBeenCalledWith('Calm', { ...keyboard, region: 'lid' })
  })

  it('keeps the list a command answered with over an older read', async () => {
    const { s } = await ready()
    const read = deferred<unknown[]>()
    sceneApi.listScenes.mockReturnValue(read.promise)
    const loading = s.loadScenes()
    await s.saveScene('Calm', keyboard)
    read.resolve([])
    await loading
    expect(s.scenes.value).toEqual([calm])
    s.dropAll()
    expect(s.scenes.value).toEqual([])
  })
})
