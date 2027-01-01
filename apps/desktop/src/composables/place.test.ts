import { describe, expect, it, vi } from 'vitest'

vi.mock('../api/candeo', () => ({}))

import type { Rule, RuleLayer } from '../api/candeo'
import type { KeyInfo } from '../api/types'
import {
  keysAt,
  litAt,
  placeName,
  placeOf,
  placesOver,
  positionsOfKeys,
  withKey,
  withKeys,
  withPlace,
  withRuleLook,
  type Board,
} from './place'
import { withRuleEffect } from './rules'

const show = { effect: 'shipped:Clock', params: { size: 2 }, bindings: { colour: 'signal:status' } }

const clock: Rule = {
  id: 'clock',
  name: 'Clock on the hour',
  enabled: true,
  devices: [{ vid: 1, pid: 2 }],
  when: { kind: 'cron', expr: '0 * * * *' },
  show,
  for: { seconds: 10 },
}

const { show: _show, ...bare } = clock

const layered = (layer: Partial<RuleLayer>): Rule => ({ ...bare, layer: { ...show, ...layer } })

const topKeys = {
  group: 'functionRow',
  keys: ['29', '02', '03', '04', '05', '06', '07', '08', '09', '0a', '0b', '0c', '0d'],
}

/** A keyboard of four keys: Escape, F1, 1, Q. */
function board(pid: number, groups: Record<string, number[]>): Board {
  const keys = [0, 1, 2, 3].map((index) => ({ index }) as KeyInfo)
  return {
    vid: 1,
    pid,
    name: `Keyboard ${pid}`,
    layout: { keys },
    groups: Object.entries(groups).map(([id, positions]) => ({ id, positions })),
  }
}

const full = board(2, { escape: [0], wasd: [3], functionRow: [1], numberRow: [2] })
const small = board(3, { escape: [0], wasd: [3], numberRow: [2] })

describe('place', () => {
  it('goes over the lighting and back with its effect, settings and signals', () => {
    const over = withPlace(clock, 'whole')
    expect(over).toEqual({ ...bare, layer: { ...show, blend: 'screen', opacity: 100 } })
    expect(withPlace(over, 'topKeys')).toEqual({
      ...bare,
      layer: { ...show, mask: topKeys, blend: 'cover', opacity: 100 },
    })
    expect(withPlace(over, 'group:wasd').layer).toEqual({
      ...show,
      mask: { group: 'wasd' },
      blend: 'cover',
      opacity: 100,
    })
    expect(withPlace(over, 'replace')).toEqual(clock)
    // It waited for a press on its keys: it has none any more.
    const waiting = { ...over, for: { seconds: 10, untilPressed: true } }
    expect(withPlace(waiting, 'replace')).toEqual(clock)
    expect(withPlace(waiting, 'group:wasd').for).toEqual(waiting.for)
  })

  it('shows a firmware effect in place of the lighting only', () => {
    const wave = withRuleEffect(layered({ mask: topKeys, blend: 'cover', opacity: 40 }), () => ({
      effect: 'hardware:wave',
      params: {},
    }))
    expect(wave).toEqual({ ...bare, show: { effect: 'hardware:wave', params: {} } })
    expect(placesOver(wave, [full], 'automations')).toEqual([])
    expect(placesOver(wave, [full], 'games')).toEqual([])
    expect(withPlace(wave, 'whole')).toBe(wave)
  })

  it('offers the keys every keyboard of the rule has, and the ones the rule is on', () => {
    expect(placesOver(clock, [full], 'automations')).toEqual([
      'whole',
      'topKeys',
      'group:escape',
      'group:wasd',
      'group:functionRow',
      'group:numberRow',
    ])
    expect(placesOver(clock, [full, small], 'automations')).toEqual([
      'whole',
      'group:escape',
      'group:wasd',
      'group:numberRow',
    ])
    // A game's bars come first, then the same places.
    const groups = ['group:escape', 'group:wasd', 'group:functionRow', 'group:numberRow']
    expect(placesOver(clock, [full], 'games')).toEqual(['topKeys', 'whole', ...groups])
    const common = ['whole', 'group:escape', 'group:wasd', 'group:numberRow']
    expect(placesOver(clock, [full, small], 'games')).toEqual(common)
    expect(placesOver(layered({ mask: topKeys }), [full, small], 'games')).toEqual([...common, 'topKeys'])
    // A keyboard nothing is known of: no key is said to be there.
    const unknown = { ...small, layout: null, groups: null }
    expect(placesOver(clock, [full, unknown], 'automations')).toEqual(['whole'])
  })

  it('draws each place from the keyboard it is on, and names its keys', () => {
    expect(litAt('topKeys', full, null)).toEqual([1, 2])
    expect(litAt('topKeys', small, null)).toEqual([2])
    expect(litAt('whole', small, null)).toEqual([0, 1, 2, 3])
    expect(litAt('group:functionRow', small, null)).toEqual([])
    expect(litAt('byHand', full, [3])).toEqual([3])
    expect(litAt('topKeys', { ...full, groups: null }, null)).toBeNull()
    expect(placeName('topKeys')).toBe('Function keys and number keys')
    expect(placeName('group:wasd')).toBe('Movement keys')
    const names = (['whole', 'topKeys', 'group:functionRow', 'group:numberRow', 'byHand'] as const).map(placeName)
    expect(names.filter((n) => /row/i.test(n))).toEqual([])
  })

  it('reads a mask or a blend no screen writes as set by hand, and keeps it', () => {
    const kept = [
      layered({ mask: { group: 'functionRow', keys: ['29'] } }),
      layered({ mask: { group: 'functionRow', keys: [29] as unknown as string[] } }),
      layered({ mask: { group: 'functionRow', keys: null } as unknown as RuleLayer['mask'] }),
      layered({ mask: { group: 'keypad' } }),
      layered({ mask: { keys: ['29', 'Escape'] } }),
      layered({ mask: { keys: [] } }),
      layered({ mask: { keys: ['29'], lights: [3] } as RuleLayer['mask'] }),
      layered({ mask: { group: 'wasd', region: 'lid' } as RuleLayer['mask'] }),
      layered({ mask: topKeys, blend: 'glow' as RuleLayer['blend'] }),
    ]
    for (const rule of kept) {
      expect(placeOf(rule)).toBe('byHand')
      expect(placesOver(rule, [full], 'games')).toEqual([
        'topKeys',
        'whole',
        'group:escape',
        'group:wasd',
        'group:functionRow',
        'group:numberRow',
        'byHand',
      ])
      expect(withPlace(rule, 'byHand')).toBe(rule)
      const edited = withRuleEffect(rule, (e) => ({ ...e, params: { size: 3 } }))
      expect(edited.layer).toEqual({ ...rule.layer, params: { size: 3 } })
    }
    expect(withPlace(clock, 'byHand')).toBe(clock)
  })

  it('knows the function and number keys in any order and case', () => {
    const mask = { group: 'functionRow', keys: [...topKeys.keys].reverse().map((k) => k.toUpperCase()) }
    const rule = layered({ mask, blend: 'add' })
    expect(placeOf(rule)).toBe('topKeys')
    expect(withPlace(rule, 'topKeys')).toBe(rule)
    expect(withRuleEffect(rule, (e) => ({ ...e, params: {} })).layer?.mask).toEqual(mask)
    // One key twice in place of another is another mask.
    const twice = { ...topKeys, keys: [...topKeys.keys.slice(1), '02'] }
    expect(placeOf(layered({ mask: twice }))).toBe('byHand')
  })

  it('keeps the opacity set in Automations, and blends as the place asks', () => {
    const faint = layered({ mask: topKeys, blend: 'cover', opacity: 40 })
    expect(withPlace(faint, 'whole').layer).toEqual({ ...show, blend: 'screen', opacity: 40 })
    expect(withRuleLook(faint, { blend: 'add' }).layer).toEqual({ ...faint.layer, blend: 'add' })
    expect(withRuleLook(faint, { opacity: 0 }).layer).toEqual({ ...faint.layer, opacity: 0 })
    expect(withRuleLook(clock, { opacity: 40 })).toBe(clock)
  })

  it('draws on keys chosen one by one', () => {
    const chosen = withKeys(layered({ mask: topKeys, blend: 'add', opacity: 40 }), ['01', 'e01d'])
    expect(chosen).toEqual({
      ...bare,
      layer: { ...show, mask: { keys: ['01', 'e01d'] }, blend: 'cover', opacity: 40 },
    })
    expect(placeOf(chosen)).toBe('keys')
    expect(placeName('keys')).toBe('Chosen keys')
    expect(placesOver(chosen, [small], 'games')).toEqual([...placesOver(clock, [small], 'games'), 'keys'])
    expect(litAt('keys', full, [0])).toEqual([0])
    expect(withPlace(chosen, 'keys')).toBe(chosen)
    // Chosen again, they keep the blend set since.
    expect(withKeys(withRuleLook(chosen, { blend: 'add' }), ['02']).layer).toEqual({
      ...chosen.layer,
      mask: { keys: ['02'] },
      blend: 'add',
    })
    expect(withKeys(chosen, [])).toBe(chosen)
    expect(placeOf(layered({ mask: { keys: ['E01D'] } }))).toBe('keys')
  })

  it('chooses a key on every keyboard that has it', () => {
    const key = (index: number, scancode?: number) => ({ index, scancode }) as KeyInfo
    const wide = { ...full, layout: { keys: [key(4, 0x01), key(5, 0xe01d), key(6)] } }
    const narrow = { ...small, layout: { keys: [key(0, 0xe01d), key(1, 0x02)] } }
    expect(keysAt([{ board: wide, lit: [5, 6] }, { board: narrow, lit: [0, 1] }])).toEqual(['02', 'e01d'])
    const keys = withKey(['02'], wide, 5, true)
    expect(keys).toEqual(['02', 'e01d'])
    expect(positionsOfKeys(wide, keys)).toEqual([5])
    expect(positionsOfKeys(narrow, keys)).toEqual([0, 1])
    expect(withKey(keys, narrow, 0, false)).toEqual(['02'])
    // Fn sends nothing: no rule can name it.
    expect(withKey(keys, wide, 6, true)).toEqual(keys)
    expect(positionsOfKeys(wide, ['01'])).toEqual([4])
  })
})
