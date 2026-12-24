/**
 * Games (`docs/design/game-state-integration.md` §4): whether they are on, what
 * a game is saying now, and its *while playing* rule.
 *
 * Module-level state for the switch, like `useDevice`: the rail shows the Games
 * tab from it, and Settings turns it on.
 */

import { ref } from 'vue'

import * as api from '../api/candeo'
import type { HeldSignal, Rule } from '../api/candeo'
import type { DeviceRef } from '../api/types'
import { message, warn } from '../api/journal'
import { haveTopKeys, withPlace, type Board } from './place'
import { editable, newId, ruleEffect, withRuleEffect } from './rules'

/** Valve's game state integration is on: the Games tab shows. */
export const valveGames = ref(false)

export async function refreshGames(): Promise<void> {
  try {
    valveGames.value = (await api.getSignalsApi()).valveGames
  } catch (e) {
    warn('games', `games switch not read: ${message(e, 'en')}`, e)
  }
}

export async function setValveGames(on: boolean): Promise<void> {
  valveGames.value = (await api.setValveGames(on)).valveGames
}

/** What `game` says now: its signals, `cs2.health` and the others, by name. */
export function gameSignals(held: readonly HeldSignal[], game: string): HeldSignal[] {
  return held.filter((s) => s.name.startsWith(`${game}.`)).sort((a, b) => a.name.localeCompare(b.name))
}

/** The signal present for as long as a match is: the round's phase. */
export function playingSignal(game: string): string {
  return `${game}.phase`
}

/** Whether a match is under way: the game is saying which phase its round is in. */
export function playing(held: readonly HeldSignal[], game: string): boolean {
  return held.some((s) => s.name === playingSignal(game))
}

/** Whether an entry of the file is about `game`, one nobody can read included. */
function names(rule: unknown, game: string): boolean {
  return typeof rule === 'object' && rule !== null && (rule as Partial<Rule>).game === game
}

/**
 * The game's *while playing* rule: the first of its entries that has the shape
 * of a rule, whatever else a file edited by hand holds.
 */
export function gameRule(rules: readonly unknown[], game: string): Rule | undefined {
  return rules.find((r): r is Rule => editable(r) && r.game === game)
}

/**
 * Whether a rule's effect, devices, place and settings are set on its game's
 * card. Another rule naming the game, written by hand, is on no card.
 */
export function setOnItsCard(rules: readonly unknown[], rule: Rule): boolean {
  return rule.game !== undefined && gameRule(rules, rule.game) === rule
}

/** What *while playing* shows, and where. */
export interface WhilePlaying {
  effect: string
  devices: DeviceRef[]
}

/**
 * The rules once a game is connected: its *while playing* made if it has none,
 * the game's own effect on the devices Candeo controls, since connecting a game
 * is wanting its lighting during a match. One already there, perhaps changed,
 * is kept. The same array when nothing changes.
 */
export function withGameConnected(
  rules: readonly unknown[],
  game: string,
  name: string,
  wanted: WhilePlaying | null,
  boards: readonly Board[],
): readonly unknown[] {
  return gameRule(rules, game) ? rules : withNewGameRule(rules, game, name, wanted, boards)
}

/**
 * The rules with the game's *while playing* made, in place of every entry
 * naming the game: one nobody can read would come back once this one is gone.
 *
 * It draws over the user's lighting, on the function and number keys, when each
 * keyboard of `boards` — those of its devices — has them; otherwise it replaces
 * it. It goes first: during a match, the game's effect wins over a clock on the
 * hour. With no effect or no device, there is nothing to make.
 */
export function withNewGameRule(
  rules: readonly unknown[],
  game: string,
  name: string,
  wanted: WhilePlaying | null,
  boards: readonly Board[],
): readonly unknown[] {
  if (!wanted?.effect || wanted.devices.length === 0) return rules
  const made: Rule = {
    id: newId(),
    name,
    enabled: true,
    devices: wanted.devices,
    when: { kind: 'signal', name: playingSignal(game), equals: '', hold: true },
    show: { effect: wanted.effect, params: {}, bindings: {} },
    for: { seconds: 10 },
    game,
  }
  const rule = haveTopKeys(boards) ? withPlace(made, 'topKeys') : made
  return [rule, ...rules.filter((r) => !names(r, game))]
}

/**
 * The rules with the game's *while playing* changed, and nothing else: its
 * place in the list, its name and its trigger may have been changed in
 * Automations. The same array when nothing changes.
 */
export function withGameRuleChanged(
  rules: readonly unknown[],
  game: string,
  change: (rule: Rule) => Rule,
): readonly unknown[] {
  const rule = gameRule(rules, game)
  if (!rule) return rules
  const changed = change(rule)
  return changed === rule ? rules : rules.map((r) => (r === rule ? changed : r))
}

/** The rule showing `effect` on `devices`, where and how it did. */
export function playingOn(rule: Rule, { effect, devices }: WhilePlaying): Rule {
  const shown =
    effect === ruleEffect(rule).effect ? rule : withRuleEffect(rule, (kept) => ({ ...kept, effect }))
  return { ...shown, devices }
}

/** The rules without any entry naming the game. The same array when it has none. */
export function withoutGameRules(rules: readonly unknown[], game: string): readonly unknown[] {
  return rules.some((r) => names(r, game)) ? rules.filter((r) => !names(r, game)) : rules
}

/**
 * Disconnects a game: its rules go first, since a disconnected game plays no
 * match. If they cannot be removed, the game stays connected; if disconnecting
 * fails, its card offers to make its rule again.
 */
export async function leaveGame<T>(
  rules: readonly unknown[],
  game: string,
  save: (rules: readonly unknown[]) => Promise<void>,
  disconnect: (game: string) => Promise<T>,
): Promise<T> {
  await save(withoutGameRules(rules, game))
  return disconnect(game)
}

/** The effects offered as a layer: a game's shows during its matches, by its rule. */
export function offeredAsLayer<E extends { game?: string | null }>(effects: readonly E[]): E[] {
  return effects.filter((e) => e.game == null)
}
