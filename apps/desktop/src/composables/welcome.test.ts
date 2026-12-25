import { describe, expect, it } from 'vitest'

import type { DeviceInfo, UnsupportedDevice } from '../api/types'
import { ids } from './devicesPage'
import { firstEffects, useWelcome, welcomeStep, type Offered } from './welcome'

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

describe('what the welcome shows', () => {
  it('waits for the list to be read', () => {
    expect(welcomeStep([], [], null, false)).toBeNull()
  })

  it('offers the device plugged in, before one to try or one not supported', () => {
    expect(welcomeStep([away, untried, plugged], [unknown], null, false)).toEqual({
      kind: 'ready',
      devices: [plugged],
    })
  })

  it('offers every device plugged in', () => {
    const second = device('Second keyboard', 0x0293, { present: true })
    expect(welcomeStep([away, plugged, second], [], null, false)).toEqual({
      kind: 'ready',
      devices: [plugged, second],
    })
  })

  it('offers a definition to try, then a device not supported, then to plug one in', () => {
    expect(welcomeStep([away, untried], [unknown], null, false)).toEqual({
      kind: 'untried',
      devices: [untried],
    })
    expect(welcomeStep([away], [unknown], null, false)).toEqual({
      kind: 'unsupported',
      devices: [unknown],
    })
    expect(welcomeStep([away], [], null, false)?.kind).toBe('none')
  })

  it('never comes back to someone who controlled a device, released or unplugged since', () => {
    for (const state of ['adopted', 'ignored'] as const) {
      const known = device('Once controlled', 0x0002, { state })
      expect(welcomeStep([known, plugged], [], null, false)).toBeNull()
    }
  })

  it('goes on to the first effect once the device controlled from here is open', () => {
    const open: DeviceInfo = { ...plugged, state: 'adopted', open: true }
    expect(welcomeStep([away, open], [], ids(plugged), false)).toEqual({ kind: 'pick', device: open })
    // Being opened: nothing changes until it is.
    expect(welcomeStep([away, plugged], [], ids(plugged), false)?.kind).toBe('ready')
  })

  it('leaves to the usual screens a device that did not open', () => {
    const closed: DeviceInfo = { ...plugged, state: 'adopted' }
    expect(welcomeStep([away, closed], [], ids(plugged), false)).toBeNull()
  })

  it('leaves to the usual screens a device split into regions', () => {
    const split: DeviceInfo = { ...plugged, state: 'adopted', open: true, split: true }
    expect(welcomeStep([away, split], [], ids(plugged), false)).toBeNull()
  })

  it('stays away once skipped', () => {
    expect(welcomeStep([plugged], [], null, true)).toBeNull()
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
})

describe('once every device is forgotten', () => {
  it('shows again to someone who had left it', () => {
    const { picking, skipped, leave, restart } = useWelcome()
    leave()
    expect(welcomeStep([plugged], [], picking.value, skipped.value)).toBeNull()

    restart()

    expect(welcomeStep([plugged], [], picking.value, skipped.value)).toEqual({
      kind: 'ready',
      devices: [plugged],
    })
  })
})
