// What the Automations tab computes about rules, apart from drawing them (#106).
//
// Pure, so the tab's decisions — how an expression reads as chips and back, how a
// duration reads, what a new rule or an example holds, how the list reorders —
// are tested without mounting anything.

import type { DeviceRef } from '../api/types'
import type {
  EffectManifest,
  EffectParams,
  HeldSignal,
  Rule,
  RuleMask,
  RuleShow,
  SignalTrigger,
} from '../api/candeo'
import { startingParams } from '../api/candeo'
import type { Board } from './place'
import { signalText } from './signals'

// ---------------------------------------------------------------- when

/**
 * How often, as the simple chips say it. Anything else is an expression someone
 * writes in the advanced field.
 */
export type Frequency =
  | { kind: 'minute' }
  | { kind: 'quarter' }
  | { kind: 'hour' }
  | { kind: 'at'; time: string }

/** Days of the week, 0 for Sunday as cron counts them, sorted, at least one. */
export type Days = number[]

/** A cron expression the chips can show. */
export interface Simple {
  frequency: Frequency
  days: Days
}

export const EVERY_DAY: Days = [0, 1, 2, 3, 4, 5, 6]
export const WEEKDAYS: Days = [1, 2, 3, 4, 5]
export const WEEKEND: Days = [0, 6]

/**
 * The chips for an expression, or `null` when only the advanced field can show
 * it. Only the five-field shapes the chips write are read back: a rule someone
 * wrote by hand stays theirs, in the field they wrote it in.
 */
export function readSimple(expr: string): Simple | null {
  const fields = expr.trim().split(/\s+/)
  if (fields.length !== 5) return null
  const [minute, hour, day, month, weekday] = fields
  if (day !== '*' || month !== '*') return null
  const days = readDays(weekday)
  if (!days) return null

  if (minute === '*' && hour === '*') return { frequency: { kind: 'minute' }, days }
  if (minute === '*/15' && hour === '*') return { frequency: { kind: 'quarter' }, days }
  if (minute === '0' && hour === '*') return { frequency: { kind: 'hour' }, days }
  if (/^\d{1,2}$/.test(minute) && /^\d{1,2}$/.test(hour)) {
    const m = Number(minute)
    const h = Number(hour)
    if (m <= 59 && h <= 23) return { frequency: { kind: 'at', time: `${pad(h)}:${pad(m)}` }, days }
  }
  return null
}

/** The expression for chips: five fields, the way `readSimple` reads them back. */
export function writeSimple(simple: Simple): string {
  const weekday = writeDays(simple.days)
  switch (simple.frequency.kind) {
    case 'minute':
      return `* * * * ${weekday}`
    case 'quarter':
      return `*/15 * * * ${weekday}`
    case 'hour':
      return `0 * * * ${weekday}`
    case 'at': {
      const [h, m] = simple.frequency.time.split(':').map(Number)
      return `${m} ${h} * * ${weekday}`
    }
  }
}

function readDays(field: string): Days | null {
  if (field === '*') return [...EVERY_DAY]
  if (!/^[\d,-]+$/.test(field)) return null
  const days = new Set<number>()
  for (const part of field.split(',')) {
    const range = /^(\d)(?:-(\d))?$/.exec(part)
    if (!range) return null
    const from = Number(range[1])
    const to = range[2] === undefined ? from : Number(range[2])
    if (from > to || to > 7) return null
    // Cron reads 7 as Sunday too.
    for (let d = from; d <= to; d++) days.add(d % 7)
  }
  return [...days].sort((a, b) => a - b)
}

function writeDays(days: Days): string {
  const sorted = [...new Set(days)].sort((a, b) => a - b)
  if (sorted.length === 7) return '*'
  if (same(sorted, WEEKDAYS)) return '1-5'
  return sorted.join(',')
}

export function same(a: readonly number[], b: readonly number[]): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i])
}

function pad(n: number): string {
  return String(n).padStart(2, '0')
}

/** The rule's cron expression, or `null` for a rule that waits for something else than a time. */
export function expression(rule: Rule): string | null {
  return rule.when.kind === 'cron' ? rule.when.expr : null
}

/** What the idle choice offers, in minutes; any number of minutes stays possible. */
export const IDLE_PRESETS: readonly number[] = [1, 5, 10, 15, 30, 60]

// ---------------------------------------------------------------- applications

/**
 * The program someone typed, by its file name as a rule keeps it, or `null` when
 * Windows gives no file such a name. Without an extension, it is an `.exe`. The same rule as
 * `valid_name` in `src-tauri/src/front.rs`.
 */
export function programName(typed: string): string | null {
  const named = typed.trim()
  if (named === '') return null
  const name = /.\.[^.\s]+$/.test(named) ? named : `${named}.exe`
  return [...name].length <= 255 && !/[<>:"/\\|?*\p{Cc}]/u.test(name) ? name : null
}

/** A program as a sentence says it: `Code` for `Code.exe`. */
export function programLabel(name: string): string {
  return name.replace(/(.)\.exe$/i, '$1')
}

// ---------------------------------------------------------------- signals

/**
 * What can name a signal: 1 to 64 letters, digits or `_ - . :`, ASCII only.
 * The same rule as `valid_name` in `src-tauri/src/signals/store.rs`, so that a
 * name the tab accepts is never refused on saving.
 */
const SIGNAL_NAME = /^[A-Za-z0-9_.:-]{1,64}$/

export function validSignalName(name: string): boolean {
  return SIGNAL_NAME.test(name)
}

/** Whether a rule holds while its signal does, rather than flashing at each receipt. */
export function holds(when: Rule['when']): boolean {
  return when.kind === 'signal' && when.hold !== false
}

/**
 * The trigger for a signal someone named in a rule, or `null` when the name
 * cannot be one.
 *
 * Left empty, the value is the one that signal holds now: send it, see it, then
 * write the rule. A rule that already waited for a signal keeps its duration;
 * otherwise it holds, as a state someone pushes once is meant to.
 */
export function signalTrigger(
  name: string,
  equals: string,
  current: Rule['when'] | null,
  held: readonly HeldSignal[],
): SignalTrigger | null {
  const named = name.trim()
  if (!validSignalName(named)) return null
  const now = held.find((s) => s.name === named)
  return {
    kind: 'signal',
    name: named,
    equals: equals === '' && now ? signalText(now.value) : equals,
    hold: current?.kind === 'signal' ? holds(current) : true,
  }
}

/** A signal rule shown for as long as the value holds. Its `for` stays, for Try. */
export function whileItHolds(rule: Rule): Rule {
  if (rule.when.kind !== 'signal') return rule
  const { untilPressed: _, ...kept } = rule.for ?? { seconds: 10 }
  return { ...rule, when: { ...rule.when, hold: true }, ...(rule.for && { for: kept }) }
}

/** A signal rule flashed for `seconds` at each receipt of the value. */
export function flashedFor(rule: Rule, seconds: number): Rule {
  return rule.when.kind === 'signal'
    ? { ...rule, when: { ...rule.when, hold: false }, for: { seconds } }
    : rule
}

// ---------------------------------------------------------------- until a press

/** Whether a rule can last until a press: Rust refuses it elsewhere (`Rule::problem`). */
function canWait(rule: Rule): boolean {
  return rule.layer !== undefined && rule.game === undefined && starts(rule.when) && !holds(rule.when)
}

/** Whether a trigger says when something starts, not only what goes on. */
function starts(when: Rule['when']): boolean {
  return when.kind === 'cron' || when.kind === 'signal'
}

/** Whether a rule's layer stays until one of its keys is pressed. */
export function untilPressed(rule: Rule): boolean {
  return rule.for?.untilPressed === true && canWait(rule)
}

/** The rule's layer kept until one of its keys is pressed; tried, it shows for ten seconds. */
export function lastingUntilPressed(rule: Rule): Rule {
  const when = rule.when.kind === 'signal' ? { ...rule.when, hold: false } : rule.when
  return { ...rule, when, for: { seconds: 10, untilPressed: true } }
}

/** The rule without the press it waits for, where what it became waits for none. */
export function settled(rule: Rule): Rule {
  return rule.for?.untilPressed === true && !canWait(rule) ? { ...rule, for: { seconds: rule.for.seconds } } : rule
}

/** The rule waiting for something else. One that lasts until a press still does, where it can. */
export function withTrigger(rule: Rule, when: Rule['when']): Rule {
  const flashed = when.kind === 'signal' && untilPressed(rule) ? { ...when, hold: false } : when
  return settled({ ...rule, when: flashed })
}

/** Whether *until one of its keys is pressed* is offered: one of its keyboards has such a key. */
export function offersPress(rule: Rule, boards: readonly Board[]): boolean {
  if (!rule.layer || rule.game !== undefined || !starts(rule.when)) return false
  return boards.some((board) => hasKey(rule.layer?.mask, board))
}

/** Whether `mask` lights a key of `board` that sends something: Fn does not. */
function hasKey(mask: RuleMask | null | undefined, board: Board): boolean {
  const keys = (board.layout?.keys ?? []).filter((k) => k.scancode !== undefined)
  if (!mask) return keys.length > 0
  const group = board.groups?.find((g) => g.id === mask.group)?.positions ?? []
  const named = new Set((mask.keys ?? []).map((k) => parseInt(k, 16)))
  return keys.some((k) => group.includes(k.index) || named.has(k.scancode!))
}

// ---------------------------------------------------------------- for

/** What the "for" chip offers; any number of seconds stays possible. */
export const FOR_PRESETS: readonly number[] = [5, 10, 30, 60, 900, 3600, 28800]

/** A duration as a chip reads it: the largest unit that divides it exactly. */
export interface Duration {
  key: 'automations.hours' | 'automations.minutes' | 'automations.seconds'
  n: number
}

export function duration(seconds: number): Duration {
  if (seconds >= 3600 && seconds % 3600 === 0) {
    return { key: 'automations.hours', n: seconds / 3600 }
  }
  if (seconds >= 60 && seconds % 60 === 0) {
    return { key: 'automations.minutes', n: seconds / 60 }
  }
  return { key: 'automations.seconds', n: seconds }
}

// ---------------------------------------------------------------- rules

/**
 * Whether a rule from the file has the shape the tab can edit.
 *
 * Rules are read raw on the Rust side, one by one, so a rule edited by hand into
 * something else still reaches the window. The tab shows it as it is — with
 * Delete — rather than drawing chips over fields that are not there.
 */
export function editable(rule: unknown): rule is Rule {
  if (typeof rule !== 'object' || rule === null) return false
  const r = rule as Partial<Rule>
  return (
    typeof r.id === 'string' &&
    Array.isArray(r.devices) &&
    typeof r.when === 'object' &&
    r.when !== null &&
    ((r.when.kind === 'cron' && typeof r.when.expr === 'string') ||
      (r.when.kind === 'idle' && typeof r.when.minutes === 'number') ||
      (r.when.kind === 'app' && typeof r.when.name === 'string') ||
      (r.when.kind === 'signal' &&
        typeof r.when.name === 'string' &&
        typeof r.when.equals === 'string' &&
        (r.when.hold === undefined || typeof r.when.hold === 'boolean'))) &&
    !(r.show && r.layer) &&
    typeof (r.show ?? r.layer)?.effect === 'string'
  )
}

/** The effect a rule runs and its settings, whether it replaces or draws over. */
export function ruleEffect(rule: Rule): RuleShow {
  const effect = rule.show ?? rule.layer
  if (!effect) throw new Error(`the rule ${rule.id} runs no effect`)
  return effect
}

/**
 * The rule with another effect or other settings, still replacing or drawing
 * over as it did, where and how it did. A firmware effect draws over nothing:
 * the rule then shows it instead.
 */
export function withRuleEffect(rule: Rule, change: (effect: RuleShow) => RuleShow): Rule {
  const { show, layer, ...rest } = rule
  const { effect, params, bindings } = change(ruleEffect(rule))
  const changed: RuleShow = { effect, params, ...(bindings && { bindings }) }
  if (!layer || effect.startsWith('hardware:')) return settled({ ...rest, show: changed })
  const { effect: _effect, params: _params, bindings: _bindings, ...look } = layer
  return { ...rest, layer: { ...changed, ...look } }
}

/**
 * Whether a rule runs when its time comes. A game's *while playing* is on as
 * long as the game is connected: its card in Games sets it, and switched off
 * here it would leave the card showing a lighting that never comes. Rust reads
 * it the same way (`Rule::switched_on`).
 */
export function switchedOn(rule: Rule): boolean {
  return rule.enabled || rule.game !== undefined
}

/** A fresh identifier; rules are named by id, never by position. */
export function newId(): string {
  return crypto.randomUUID()
}

/**
 * A rule to adjust: every hour for ten seconds. Switched on: *Try* plays a rule
 * switched off too, so one left off looked ready and never answered its signal.
 */
export function blankRule(device: DeviceRef | null, effect: string): Rule {
  return {
    id: newId(),
    name: '',
    enabled: true,
    devices: device ? [device] : [],
    when: { kind: 'cron', expr: '0 * * * *' },
    show: { effect, params: {} },
    for: { seconds: 10 },
  }
}

/**
 * The examples the empty tab offers, each a disabled rule to adjust (§3.5). The
 * keyboard off when nobody is there only where the system says when that is.
 */
export function examples(
  device: DeviceRef | null,
  names: { hourly: string; night: string; away: string },
  idle: boolean,
): Rule[] {
  const devices = device ? [device] : []
  const away: Rule[] = idle
    ? [
        {
          id: newId(),
          name: names.away,
          enabled: false,
          devices,
          when: { kind: 'idle', minutes: 10 },
          show: { effect: 'hardware:off', params: {} },
          for: { seconds: 10 },
        },
      ]
    : []
  return [
    {
      id: newId(),
      name: names.hourly,
      enabled: false,
      devices,
      when: { kind: 'cron', expr: '0 * * * *' },
      show: { effect: 'shipped:Clock', params: {} },
      for: { seconds: 10 },
    },
    {
      id: newId(),
      name: names.night,
      enabled: false,
      devices,
      when: { kind: 'cron', expr: '0 22 * * *' },
      show: { effect: 'hardware:off', params: {} },
      for: { seconds: 9 * 3600 },
    },
    ...away,
  ]
}

/** The list with the rule at `from` moved to `to`: the new priority order. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const out = [...list]
  if (from < 0 || from >= out.length || to < 0 || to >= out.length || from === to) return out
  const [item] = out.splice(from, 1)
  out.splice(to, 0, item)
  return out
}

/**
 * The values the settings form shows for a rule's effect: the effect's defaults,
 * overridden by what the rule keeps, limited to what the effect still declares —
 * the rule `storage::starting_params` applies in Rust when the rule runs.
 */
export function ruleValues(
  manifest: Pick<EffectManifest, 'params'> | undefined,
  // Absent from a rule written by hand, whose effect keeps its own values.
  kept: EffectParams | undefined,
): EffectParams {
  if (!manifest) return {}
  const values = startingParams(manifest)
  for (const [id, value] of Object.entries(kept ?? {})) {
    if (manifest.params && id in manifest.params) values[id] = value
  }
  return values
}

/**
 * The rule's effect as it declares itself: its values, and no parameter reading
 * a signal, since an effect declares none.
 */
export function withoutSettings(show: RuleShow): RuleShow {
  return { effect: show.effect, params: {} }
}
