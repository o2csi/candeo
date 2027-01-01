import { describe, expect, it, vi } from 'vitest'

vi.mock('../api/candeo', () => ({}))

import type { HeldSignal, Rule } from '../api/candeo'
import {
  gameRule,
  gameSignals,
  leaveGame,
  playing,
  playingOn,
  setOnItsCard,
  withGameConnected,
  withGameRuleChanged,
  withNewGameRule,
  withoutGameRules,
} from './games'
import { placesOver, withPlace, type Board } from './place'

const held = (name: string, value: string | number): HeldSignal => ({
  name,
  value,
  received: 0,
  expires: null,
})

const clock: Rule = {
  id: 'clock',
  name: 'Clock on the hour',
  enabled: true,
  devices: [{ vid: 1, pid: 2 }],
  when: { kind: 'cron', expr: '0 * * * *' },
  show: { effect: 'shipped:Clock', params: {} },
  for: { seconds: 10 },
}

const topKeys = {
  group: 'functionRow',
  keys: ['29', '02', '03', '04', '05', '06', '07', '08', '09', '0a', '0b', '0c', '0d'],
}

function board(pid: number, groups: string[]): Board {
  return { vid: 1, pid, name: 'Keyboard', layout: null, groups: groups.map((id) => ({ id, positions: [1] })) }
}

const full = board(2, ['functionRow', 'numberRow'])
const small = board(3, ['numberRow'])
const onFull = { effect: 'shipped:Counter-Strike 2', devices: [{ vid: 1, pid: 2 }] }

/** A game's rule as someone left it in Automations. */
const changed: Rule = {
  id: 'mine',
  name: 'My match',
  enabled: false,
  devices: [{ vid: 1, pid: 2 }],
  when: { kind: 'signal', name: 'cs2.phase', equals: 'live', hold: true },
  show: { effect: 'shipped:Counter-Strike 2', params: { low: 25 }, bindings: { colour: 'signal:status' } },
  for: { seconds: 30 },
  game: 'cs2',
}

describe('games', () => {
  it('reads what a game says, and whether a match is under way', () => {
    const signals = [held('cs2.health', 64), held('build', 'ok'), held('cs2.ammo', 50)]
    expect(gameSignals(signals, 'cs2').map((s) => s.name)).toEqual(['cs2.ammo', 'cs2.health'])
    expect(playing(signals, 'cs2')).toBe(false)
    expect(playing([...signals, held('cs2.phase', 'live')], 'cs2')).toBe(true)
  })

  it('makes a rule first in the list, over the lighting, on any value of the phase', () => {
    const rules = withNewGameRule([clock], 'cs2', 'While playing', onFull, [full])
    expect(rules[1]).toBe(clock)
    expect(rules[0]).toEqual({
      id: expect.any(String),
      name: 'While playing',
      enabled: true,
      devices: [{ vid: 1, pid: 2 }],
      when: { kind: 'signal', name: 'cs2.phase', equals: '', hold: true },
      layer: {
        effect: 'shipped:Counter-Strike 2',
        params: {},
        bindings: {},
        mask: topKeys,
        blend: 'cover',
        opacity: 100,
      },
      for: { seconds: 10 },
      game: 'cs2',
    })
  })

  it('makes a rule that replaces the lighting when a keyboard lacks the keys', () => {
    const devices = [...onFull.devices, { vid: 1, pid: 3 }]
    const [rule] = withNewGameRule([], 'cs2', 'While playing', { ...onFull, devices }, [full, small])
    expect(rule).toMatchObject({ show: { effect: 'shipped:Counter-Strike 2' }, devices })
    expect(rule).not.toHaveProperty('layer')
  })

  it('makes no rule without an effect or a device', () => {
    const rules = [clock]
    for (const make of [withNewGameRule, withGameConnected]) {
      expect(make(rules, 'cs2', 'While playing', null, [])).toBe(rules)
      expect(make(rules, 'cs2', 'While playing', { ...onFull, devices: [] }, [])).toBe(rules)
      expect(make(rules, 'cs2', 'While playing', { ...onFull, effect: '' }, [full])).toBe(rules)
    }
  })

  it('makes the rule when the game is connected, and keeps one already there', () => {
    expect(gameRule(withGameConnected([clock], 'cs2', 'n', onFull, [full]), 'cs2')?.layer?.mask).toEqual(topKeys)
    const rules = [clock, changed]
    expect(withGameConnected(rules, 'cs2', 'n', onFull, [full])).toBe(rules)
  })

  it('writes the place chosen, and nothing else of the rule', () => {
    const { show, ...rest } = changed
    const on = (rule: Rule, place: 'topKeys' | 'whole' | 'replace') =>
      withGameRuleChanged([clock, rule], 'cs2', (r) => withPlace(r, place))

    const [, bars] = on(changed, 'topKeys') as Rule[]
    expect(bars).toEqual({ ...rest, layer: { ...show, mask: topKeys, blend: 'cover', opacity: 100 } })
    const [, whole] = on(bars, 'whole') as Rule[]
    expect(whole).toEqual({ ...rest, layer: { ...show, blend: 'screen', opacity: 100 } })
    expect(on(whole, 'replace')).toEqual([clock, changed])

    const faint: Rule = { ...rest, layer: { ...bars.layer!, opacity: 40 } }
    const rules = [clock, faint]
    expect(withGameRuleChanged(rules, 'cs2', (r) => withPlace(r, 'topKeys'))).toBe(rules)
    expect(on(faint, 'whole')[1]).toMatchObject({ layer: { blend: 'screen', opacity: 40 } })

    const wave: Rule = { ...rest, show: { effect: 'hardware:wave', params: {} } }
    expect(placesOver(wave, [full], 'games')).toEqual([])
  })

  it('sets on its card the first rule of a game, and no other', () => {
    const second: Rule = { ...changed, id: 'second' }
    const rules = [clock, { game: 'cs2' }, changed, second]
    expect([clock, changed, second].map((r) => setOnItsCard(rules, r))).toEqual([false, true, false])
  })

  it('keeps the place, the name and the trigger when its devices or its effect change', () => {
    const { show, ...rest } = changed
    const layer = { ...show!, mask: { group: 'wasd' }, blend: 'cover' as const, opacity: 40 }
    const rule: Rule = { ...rest, layer }
    const devices = [{ vid: 3, pid: 4 }]
    const change = (effect: string) =>
      withGameRuleChanged([clock, rule], 'cs2', (r) => playingOn(r, { effect, devices }))

    expect(change(layer.effect)).toEqual([clock, { ...rest, devices, layer }])
    expect(change('shipped:Dota 2')).toEqual([
      clock,
      { ...rest, devices, layer: { ...layer, effect: 'shipped:Dota 2' } },
    ])
  })

  it('stands an entry nobody can read, replaces it on request, and leaves none behind', () => {
    const broken = { game: 'cs2', id: 'broken', show: 'Counter-Strike 2' }
    const other = { game: 'dota2', id: 'other' }
    expect(gameRule([broken, null, 'x', changed], 'cs2')).toBe(changed)
    expect(gameRule([broken, other], 'cs2')).toBeUndefined()

    const edited = withGameRuleChanged([broken, changed], 'cs2', (r) => ({ ...r, name: 'n' }))
    expect(edited).toEqual([broken, { ...changed, name: 'n' }])

    const repaired = withNewGameRule([broken, clock, broken, other], 'cs2', 'n', onFull, [full])
    expect(repaired.slice(1)).toEqual([clock, other])
    expect(withoutGameRules(repaired, 'cs2')).toEqual([clock, other])
    expect(withoutGameRules([broken, changed, clock], 'cs2')).toEqual([clock])
  })

  it('stays connected when its rule cannot be removed', async () => {
    const calls: string[] = []
    const disconnect = async (game: string) => {
      calls.push(`disconnect ${game}`)
      return 'done'
    }
    const save = async (rules: readonly unknown[]) => {
      calls.push(`save ${rules.length}`)
    }
    await expect(
      leaveGame([changed, clock], 'cs2', () => Promise.reject(new Error('disk')), disconnect),
    ).rejects.toThrow('disk')
    expect(calls).toEqual([])
    await expect(leaveGame([changed, clock], 'cs2', save, disconnect)).resolves.toBe('done')
    expect(calls).toEqual(['save 1', 'disconnect cs2'])
  })
})
