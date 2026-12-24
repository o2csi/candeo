import { describe, expect, it, vi } from 'vitest'

vi.mock('../api/candeo', () => ({}))

import type { OverlayStatus, Rule } from '../api/candeo'
import { offeredAsLayer } from './games'
import { overlaySentence, ruleLines } from './ruleLines'

const device = { vid: 1, pid: 2 }

const clock: Rule = {
  id: 'clock',
  name: 'Clock on the hour',
  enabled: true,
  devices: [{ vid: 3, pid: 4 }, device],
  when: { kind: 'cron', expr: '0 * * * *' },
  layer: { effect: 'shipped:Clock', params: {} },
  for: { seconds: 10 },
}

const match: Rule = {
  ...clock,
  id: 'match',
  name: '',
  enabled: false,
  game: 'cs2',
  layer: { effect: 'shipped:Counter-Strike 2', params: {}, mask: { group: 'wasd' } },
}

const overlay = (rule: string, drawn: boolean): OverlayStatus => ({
  rule,
  name: '',
  effect: 'shipped:Clock',
  drawn,
})

const named = (id: string) => id.replace('shipped:', '')

describe('rule lines', () => {
  it('lists the rules drawing over a device, in their order, and where each is changed', () => {
    const { layer, ...bare } = clock
    const others: unknown[] = [
      { ...clock, id: 'off', enabled: false },
      { ...clock, id: 'elsewhere', devices: [{ vid: 3, pid: 4 }] },
      { ...bare, id: 'replaces', show: layer },
      { id: 'broken', layer: 'x' },
      null,
    ]
    const lines = ruleLines([match, ...others, clock], device, [], named, true)
    expect(lines.map((l) => [l.rule.id, l.name, l.place, l.state, l.opens])).toEqual([
      ['match', 'Counter-Strike 2', 'group:wasd', 'idle', 'games'],
      ['clock', 'Clock on the hour', 'whole', 'idle', 'automations'],
    ])
  })

  it('opens Automations for a game’s rule that no card shows', () => {
    const opens = (games: boolean) =>
      ruleLines([match, { ...match, id: 'second' }], device, [], named, games).map((l) => l.opens)
    expect(opens(true)).toEqual(['games', 'automations'])
    expect(opens(false)).toEqual(['automations', 'automations'])
  })

  it('says which are drawn now, and which wait', () => {
    const states = (overlays: OverlayStatus[]) =>
      ruleLines([match, clock], device, overlays, named, true).map((l) => l.state)
    expect(states([overlay('clock', true)])).toEqual(['idle', 'drawn'])
    expect(states([overlay('match', true), overlay('clock', false)])).toEqual(['drawn', 'waiting'])
  })

  it('lists a rule switched off while it is tried', () => {
    const off = { ...clock, enabled: false }
    const states = (overlays: OverlayStatus[]) => ruleLines([off], device, overlays, named, true).map((l) => l.state)
    expect(states([])).toEqual([])
    expect(states([overlay('clock', true)])).toEqual(['drawn'])
  })

  it('names the rule adding a layer, or says what it waits for', () => {
    expect(overlaySentence({ ...overlay('a', true), name: 'While playing' }, named)).toBe('While playing adds a layer')
    expect(overlaySentence(overlay('a', false), named)).toBe('Clock waits for one of Candeo’s effects')
  })

  it('offers no game effect as a layer', () => {
    const effects = [
      { id: 'shipped:Clock', game: null },
      { id: 'shipped:Counter-Strike 2', game: 'cs2' },
      { id: 'mine' },
    ]
    expect(offeredAsLayer(effects).map((e) => e.id)).toEqual(['shipped:Clock', 'mine'])
  })
})
