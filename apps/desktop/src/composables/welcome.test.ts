import { afterEach, describe, expect, it } from 'vitest'

import type { DeviceInfo, UnsupportedDevice } from '../api/types'
import { ids } from './devicesPage'
import {
  drawnEffect,
  firstEffects,
  guideLayer,
  phasesFor,
  useWelcome,
  welcomeStep,
  type Offered,
  type Progress,
} from './welcome'

function device(name: string, pid: number, part: Partial<DeviceInfo> = {}): DeviceInfo {
  return {
    name,
    vid: 0x1532,
    pid,
    present: false,
    state: 'detected',
    open: false,
    error: null,
    surveyedFirmware: '',
    firmware: null,
    warnings: [],
    origin: 'builtIn',
    file: null,
    definitions: [],
    unloadedChoice: null,
    unverified: false,
    lights: 'keys',
    lightCount: 106,
    hardwareBrightness: true,
    capabilities: ['matrix', 'geometry'],
    regions: [],
    split: false,
    ...part,
  }
}

const away = device('Another model', 0x0001)
const plugged = device('Keyboard', 0x0292, { present: true })
const untried = device('To try', 0x0300, { present: true, origin: 'unverified' })
const unknown: UnsupportedDevice = { maker: 'Maker', vid: 0x187c, pid: 1, collections: [] }

/** Someone at the step where their device is lit, unless said otherwise. */
function at(part: Partial<Progress> = {}): Parameters<typeof welcomeStep>[2] {
  return { phase: 'light', picking: null, choosing: false, skipped: false, again: false, ...part }
}

// Kept for the session: a test that fails midway must not decide the next one.
afterEach(() => useWelcome().restart())

describe('what the welcome shows', () => {
  it('waits for the list to be read', () => {
    expect(welcomeStep([], [], at())).toBeNull()
  })

  it('offers the device plugged in, before one to try or one not supported', () => {
    expect(welcomeStep([away, untried, plugged], [unknown], at())).toEqual({
      kind: 'ready',
      devices: [plugged],
    })
  })

  it('offers every device plugged in', () => {
    const second = device('Second keyboard', 0x0293, { present: true })
    expect(welcomeStep([away, plugged, second], [], at())).toEqual({
      kind: 'ready',
      devices: [plugged, second],
    })
  })

  it('offers a definition to try, then a device not supported, then to plug one in', () => {
    expect(welcomeStep([away, untried], [unknown], at())).toEqual({
      kind: 'untried',
      devices: [untried],
    })
    expect(welcomeStep([away], [unknown], at())).toEqual({
      kind: 'unsupported',
      devices: [unknown],
    })
    expect(welcomeStep([away], [], at())?.kind).toBe('none')
  })

  it('never comes back to someone who controlled a device, released or unplugged since', () => {
    for (const state of ['adopted', 'ignored'] as const) {
      const known = device('Once controlled', 0x0002, { state })
      expect(welcomeStep([known, plugged], [], at())).toBeNull()
    }
  })

  it('goes on to the first effect once the device controlled from here is open', () => {
    const open: DeviceInfo = { ...plugged, state: 'adopted', open: true }
    expect(welcomeStep([away, open], [], at({ picking: ids(plugged) }))).toEqual({ kind: 'effect', device: open })
    // Being opened: nothing changes until it is.
    expect(welcomeStep([away, plugged], [], at({ picking: ids(plugged) }))?.kind).toBe('ready')
  })

  it('leaves to the usual screens a device that did not open', () => {
    const closed: DeviceInfo = { ...plugged, state: 'adopted' }
    expect(welcomeStep([away, closed], [], at({ picking: ids(plugged) }))).toBeNull()
  })

  it('leaves to the usual screens a device split into regions', () => {
    const split: DeviceInfo = { ...plugged, state: 'adopted', open: true, split: true }
    expect(welcomeStep([away, split], [], at({ picking: ids(plugged) }))).toBeNull()
  })

  it('stays away once skipped', () => {
    expect(welcomeStep([plugged], [], at({ skipped: true }))).toBeNull()
  })
})

describe('the first effects offered', () => {
  function effect(name: string, part: Partial<Offered> = {}): Offered {
    return {
      name,
      nature: 'builtin',
      state: 'ready',
      game: null,
      readsKeys: false,
      readsClock: false,
      readsSignals: false,
      readsAudio: false,
      readsSystem: false,
      kinds: ['all'],
      requires: [],
      ...part,
    }
  }
  const keys = { lights: 'keys' as const, capabilities: ['matrix', 'geometry'] }
  const zones = { lights: 'zones' as const, capabilities: ['geometry'] }
  const names = (list: Offered[]) => list.map((e) => e.name)

  it('are the four chosen ones, in their order, on a keyboard', () => {
    const offered = [
      effect('Aurora'),
      effect('Breathing'),
      effect('Diagonal wave'),
      effect('Ripples', { readsKeys: true }),
      effect('Starry night'),
    ]
    expect(names(firstEffects(offered, keys))).toEqual([
      'Diagonal wave',
      'Breathing',
      'Ripples',
      'Starry night',
    ])
  })

  it('are made up to four on zones, with effects that light them alone', () => {
    const offered = [
      effect('Aurora'),
      effect('Beat pulse', { readsAudio: true }),
      effect('Breathing'),
      effect('Clock', { readsClock: true }),
      effect('Diagonal wave', { requires: ['matrix'] }),
      effect('Dota 2', { game: 'dota2' }),
      effect('Gauge', { readsSignals: true }),
      effect('Mine', { nature: 'user' }),
      effect('Ripples', { readsKeys: true }),
      effect('Starry night'),
      effect('Sweep'),
      effect('Temperature', { readsSystem: true }),
      effect('Waterfall'),
    ]
    expect(names(firstEffects(offered, zones))).toEqual([
      'Breathing',
      'Starry night',
      'Aurora',
      'Sweep',
    ])
  })

  it('leave out one that cannot run', () => {
    const offered = [effect('Diagonal wave', { state: 'broken' }), effect('Breathing')]
    expect(names(firstEffects(offered, keys))).toEqual(['Breathing'])
  })

  it('give way on the drawing to the one chosen, even out of these four', () => {
    const library = [
      { id: 'wave', ...effect('Diagonal wave') },
      { id: 'breathing', ...effect('Breathing') },
      { id: 'ripples', ...effect('Ripples') },
      { id: 'starry', ...effect('Starry night') },
      { id: 'sweep', ...effect('Sweep') },
    ]
    expect(drawnEffect(library, 'sweep')).toBe('sweep')
    expect(drawnEffect(library, null)).toBe('wave')
    expect(drawnEffect(library, 'removed since')).toBe('wave')
    expect(drawnEffect([], 'sweep')).toBeNull()
  })
})

describe('once every device is forgotten', () => {
  it('shows again to someone who had left it', () => {
    const { progress, go, leave, restart } = useWelcome()
    go('layer')
    leave()
    expect(welcomeStep([plugged], [], progress.value)).toBeNull()

    restart()

    expect(welcomeStep([plugged], [], progress.value)).toEqual({ kind: 'hello' })
  })
})

describe('the steps of the guide', () => {
  const open: DeviceInfo = { ...plugged, state: 'adopted', open: true }
  const controlled = device('Once controlled', 0x0002, { state: 'ignored' })

  it('starts by saying what Candeo does, whatever is plugged in', () => {
    expect(welcomeStep([plugged], [], at({ phase: 'hello' }))).toEqual({ kind: 'hello' })
    expect(welcomeStep([away], [unknown], at({ phase: 'hello' }))).toEqual({ kind: 'hello' })
  })

  it('goes on without a device, on the drawing alone', () => {
    expect(welcomeStep([away], [], at({ phase: 'effect' }))).toEqual({ kind: 'effect', device: null })
    expect(welcomeStep([away], [], at({ phase: 'layer' }))).toEqual({ kind: 'layer', device: null })
  })

  it('adds the layer on the device controlled from here', () => {
    expect(welcomeStep([away, open], [], at({ phase: 'layer', picking: ids(plugged) }))).toEqual({
      kind: 'layer',
      device: open,
    })
  })

  it('stays on the device while it is being opened', () => {
    const { progress, go, pick, restart } = useWelcome()
    restart()
    go('light')
    pick(ids(plugged))
    expect(welcomeStep([plugged], [], progress.value)?.kind).toBe('ready')
    expect(welcomeStep([open], [], progress.value)).toEqual({ kind: 'effect', device: open })
  })

  it('comes back when asked, and never touches the lighting someone has', () => {
    const { progress, go, replay, leave } = useWelcome()
    replay()
    expect(welcomeStep([open, controlled], [], progress.value)).toEqual({ kind: 'hello' })
    go('light')
    expect(welcomeStep([away, plugged, controlled], [], progress.value)).toEqual({ kind: 'effect', device: null })
    go('effect')
    expect(welcomeStep([open, controlled], [], progress.value)).toEqual({ kind: 'effect', device: null })
    go('layer')
    expect(welcomeStep([open, controlled], [], progress.value)).toEqual({ kind: 'layer', device: null })
    leave()
    expect(welcomeStep([open, controlled], [], progress.value)).toBeNull()
  })

  it('lights the device of someone who asks for it before controlling any', () => {
    const { progress, go, replay } = useWelcome()
    replay()
    go('light')
    expect(welcomeStep([away, plugged], [], progress.value)?.kind).toBe('ready')
  })

  it('goes back to the devices to light another one', () => {
    const second = device('Second', 0x0077, { present: true })
    const { progress, go, pick, chooseDevice } = useWelcome()
    pick(ids(plugged))
    chooseDevice()
    expect(welcomeStep([open, second], [], progress.value)).toEqual({ kind: 'ready', devices: [open, second] })

    pick(ids(second))
    expect(welcomeStep([open, second], [], progress.value)?.kind).toBe('ready')
    const lit: DeviceInfo = { ...second, state: 'adopted', open: true }
    expect(welcomeStep([open, lit], [], progress.value)).toEqual({ kind: 'effect', device: lit })

    go('layer')
    expect(welcomeStep([open, { ...lit, state: 'ignored', open: false }], [], progress.value)).toBeNull()
  })

  it('counts only the steps this person goes through', () => {
    expect(phasesFor([away, plugged], at(), true)).toEqual(['hello', 'light', 'effect', 'layer'])
    expect(phasesFor([away, open], at({ picking: ids(plugged) }), true)).toEqual(['hello', 'light', 'effect', 'layer'])
    expect(phasesFor([open], at(), true)).toEqual(['hello', 'effect', 'layer'])
    expect(phasesFor([open], at({ choosing: true }), true)).toEqual(['hello', 'light', 'effect', 'layer'])
    expect(phasesFor([controlled], at(), false)).toEqual(['hello', 'effect'])
  })
})

describe('the layer the guide adds', () => {
  it('covers the movement keys, and only them', () => {
    expect(guideLayer('shipped:Breathing')).toEqual({
      effect: 'shipped:Breathing',
      values: { color: { r: 255, g: 0, b: 0 }, period: 2 },
      mask: { group: 'wasd' },
      blend: 'cover',
    })
  })
})

describe('what was chosen in the guide', () => {
  it('stays when another tab is opened, and is forgotten once the guide is left', () => {
    const { choose, drawLayer, keepLayer, leave, replay } = useWelcome()
    choose('shipped:Ripples')
    drawLayer(true)
    keepLayer('a', 'l1')
    keepLayer('b', 'l1')
    keepLayer('b', null)

    const later = useWelcome().progress
    expect(later.value).toMatchObject({ effect: 'shipped:Ripples', drawnLayer: true, layers: { a: 'l1' } })

    leave()
    expect(later.value).toMatchObject({ effect: null, drawnLayer: false, layers: {} })
    replay()
    expect(later.value).toMatchObject({ effect: null, drawnLayer: false, layers: {} })
  })
})
