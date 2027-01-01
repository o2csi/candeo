/**
 * Where a rule draws (`docs/design/composition.md` §3.6): in place of what the
 * device runs, or over it, on all of its keys or on some.
 *
 * One question with two answers, and *where* under the first, asked the same way
 * in Automations and on a game's card. Pure: what each place writes, which are
 * offered, what each one lights on each keyboard of the rule.
 */

import type { Rule, RuleLayer, RuleMask } from '../api/candeo'
import { type Blend, OPACITY_DEFAULT } from '../api/layers'
import type { KeyInfo, OutlinePart } from '../api/types'
import { t } from '../i18n'
import { BLENDS, groupName, isKeyGroup } from './layers'
import { ruleEffect, settled } from './rules'

/**
 * `replace` is `show`; the others are `layer`: the whole keyboard, the function
 * and number keys together, a key group, keys chosen one by one, or a mask
 * someone wrote by hand.
 */
export type Place = 'replace' | 'whole' | 'topKeys' | `group:${string}` | 'keys' | 'byHand'

/** Whether what a place lights is in the rule's own mask, which Rust resolves. */
export function ownMask(place: Place): boolean {
  return place === 'keys' || place === 'byHand'
}

/**
 * The function and number keys, where the games' effects draw their bars. The
 * number keys by scancode: a mask names one group.
 */
export const TOP_KEYS: Readonly<RuleMask> = {
  group: 'functionRow',
  keys: ['29', '02', '03', '04', '05', '06', '07', '08', '09', '0a', '0b', '0c', '0d'],
}

/** A keyboard of a rule, as far as it is known: `null` until read. */
export interface Board {
  vid: number
  pid: number
  name: string
  layout: { keys: readonly KeyInfo[]; outline?: readonly OutlinePart[] } | null
  /** The key groups it has, with what each lights, in the order pickers list them. */
  groups: ReadonlyArray<{ id: string; positions: readonly number[] }> | null
}

/** `a` comes from the file: written by hand, a key may be anything. */
function sameKeys(a: readonly unknown[], b: readonly string[]): boolean {
  const left = new Set(a.map((k) => String(k).toLowerCase()))
  return left.size === b.length && b.every((k) => left.has(k))
}

/** As masks write them, `29` or `e01d`. */
function areScancodes(keys: unknown): boolean {
  const written = (k: unknown) => typeof k === 'string' && /^(e[01])?[0-9a-f]{2}$/i.test(k)
  return Array.isArray(keys) && keys.length > 0 && keys.every(written)
}

function placeOfMask(mask: RuleMask | null | undefined): Place {
  if (!mask) return 'whole'
  const { group, keys = [], ...others } = mask
  if (group === undefined && Object.keys(others).length === 0 && areScancodes(keys)) return 'keys'
  if (group === undefined || !Array.isArray(keys) || Object.keys(others).length > 0) return 'byHand'
  if (keys.length === 0) return isKeyGroup(group) ? `group:${group}` : 'byHand'
  return group === TOP_KEYS.group && sameKeys(keys, TOP_KEYS.keys!) ? 'topKeys' : 'byHand'
}

/** Where the rule draws now. */
export function placeOf(rule: Rule): Place {
  if (!rule.layer) return 'replace'
  const { blend, mask } = rule.layer
  return blend && !BLENDS.includes(blend) ? 'byHand' : placeOfMask(mask)
}

function maskOfPlace(place: Place): RuleMask | undefined {
  if (place === 'topKeys') return { group: TOP_KEYS.group, keys: [...TOP_KEYS.keys!] }
  return place.startsWith('group:') ? { group: place.slice('group:'.length) } : undefined
}

/**
 * The rule drawing there instead, its effect and settings the same. The whole
 * keyboard lets what is under it through; a few keys are covered, to be read.
 * A rule over the lighting keeps its opacity.
 *
 * The same rule when nothing changes: the place it has already, one that only
 * its own mask says, or a firmware effect, which draws over nothing.
 */
export function withPlace(rule: Rule, place: Place): Rule {
  if (ownMask(place) || place === placeOf(rule)) return rule
  if (place === 'replace') {
    const { show: _show, layer: _layer, ...rest } = rule
    return settled({ ...rest, show: shownBy(rule) })
  }
  return drawnOver(rule, maskOfPlace(place), place === 'whole' ? 'screen' : 'cover')
}

/**
 * The rule drawing on these keys, by scancode. Keys chosen again keep the blend
 * they had. The same rule without a key, or for a firmware effect.
 */
export function withKeys(rule: Rule, keys: readonly string[]): Rule {
  if (keys.length === 0) return rule
  const blend = placeOf(rule) === 'keys' ? rule.layer?.blend : undefined
  return drawnOver(rule, { keys: [...keys] }, blend ?? 'cover')
}

function shownBy(rule: Rule) {
  const { effect, params, bindings } = ruleEffect(rule)
  return { effect, params: params ?? {}, ...(bindings && { bindings }) }
}

function drawnOver(rule: Rule, mask: RuleMask | undefined, blend: Blend): Rule {
  const { show: _show, layer, ...rest } = rule
  const kept = shownBy(rule)
  if (kept.effect.startsWith('hardware:')) return rule
  const drawn: RuleLayer = {
    ...kept,
    ...(mask && { mask }),
    blend,
    opacity: layer?.opacity ?? OPACITY_DEFAULT,
  }
  return { ...rest, layer: drawn }
}

/** The rule's layer with another blend or opacity; a rule without one is unchanged. */
export function withRuleLook(rule: Rule, look: { blend?: Blend; opacity?: number }): Rule {
  return rule.layer ? { ...rule, layer: { ...rule.layer, ...look } } : rule
}

/** Whether every keyboard has the function and the number keys. */
export function haveTopKeys(boards: readonly Board[]): boolean {
  return boards.length > 0 && boards.every((b) => has(b, 'functionRow') && has(b, 'numberRow'))
}

function has(board: Board, group: string): boolean {
  return board.groups?.some((g) => g.id === group) ?? false
}

/**
 * The places to draw over the lighting offered for a rule on `boards`: those
 * every one of them has the keys for, and the one the rule has, whatever its
 * keyboards. None for a firmware effect.
 *
 * The first is what *keep my lighting underneath* starts from: the function and
 * number keys on a game's card, the whole keyboard in Automations.
 */
export function placesOver(rule: Rule, boards: readonly Board[], screen: 'games' | 'automations'): Place[] {
  if (ruleEffect(rule).effect.startsWith('hardware:')) return []
  const common = boards.length === 0 ? [] : (boards[0].groups ?? [])
  const top: Place[] = haveTopKeys(boards) ? ['topKeys'] : []
  const groups = common
    .filter((g) => boards.every((b) => has(b, g.id)))
    .map((g): Place => `group:${g.id}`)
  const places: Place[] = [...(screen === 'games' ? [...top, 'whole' as const] : ['whole' as const, ...top]), ...groups]
  const now = placeOf(rule)
  return now === 'replace' || places.includes(now) ? places : [...places, now]
}

/** A place's name: read out, and shown on hover of its drawings, never beside them. */
export function placeName(place: Place): string {
  switch (place) {
    case 'replace':
      return t('place.replace')
    case 'whole':
      return t('layers.mask.whole')
    case 'topKeys':
      return t('place.topKeys')
    case 'keys':
      return t('place.keys')
    case 'byHand':
      return t('place.byHand')
    default:
      return groupName(place.slice('group:'.length))
  }
}

/**
 * What a place lights on a keyboard, for its drawing; `null` while unknown.
 * `own` is what the rule's own mask lights there, which Rust resolves.
 */
export function litAt(
  place: Place,
  board: Board,
  own: readonly number[] | null,
): readonly number[] | null {
  if (ownMask(place)) return own
  if (place === 'whole') return board.layout?.keys.map((k) => k.index) ?? null
  if (place === 'replace' || board.groups === null) return null
  const ids = place === 'topKeys' ? ['functionRow', 'numberRow'] : [place.slice('group:'.length)]
  return board.groups.filter((g) => ids.includes(g.id)).flatMap((g) => g.positions)
}

// ------------------------------------------------------------- choosing keys

/** A key as a mask names it; `null` for one without a scancode, like Fn. */
function codeAt(board: Board, position: number): string | null {
  const code = board.layout?.keys.find((k) => k.index === position)?.scancode
  return code === undefined ? null : code.toString(16).padStart(2, '0')
}

/** The keys lit at these positions of each keyboard, each once. */
export function keysAt(lit: ReadonlyArray<{ board: Board; lit: readonly number[] | null }>): string[] {
  const codes = lit.flatMap((b) => (b.lit ?? []).map((p) => codeAt(b.board, p)))
  return [...new Set(codes.filter((code) => code !== null))].sort()
}

/** Where a keyboard has these keys. */
export function positionsOfKeys(board: Board, keys: readonly string[]): number[] {
  const wanted = new Set(keys)
  const here = board.layout?.keys.map((k) => k.index) ?? []
  return here.filter((p) => wanted.has(codeAt(board, p) ?? ''))
}

/** The keys with the one at `position` in or out, on every keyboard that has it. */
export function withKey(keys: readonly string[], board: Board, position: number, on: boolean): string[] {
  const code = codeAt(board, position)
  const others = keys.filter((k) => k !== code)
  return on && code !== null ? [...others, code].sort() : others
}
