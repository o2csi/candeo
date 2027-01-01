/**
 * The last changes to the lighting, in words (#427): what changed on a device,
 * and who or which rule did it.
 *
 * Pure, so each phrasing is tested without a device or a rule.
 */

import { BRIGHTNESS_DEFAULT, type ActivityCause, type ActivityChange } from '../api/candeo'
import { t } from '../i18n'
import { editable } from './rules'
import { apartName, showsSomething } from './shownNames'

/** What changed. `effectName` names an effect from its key. */
export function changeText(change: ActivityChange, effectName: (key: string) => string): string {
  switch (change.kind) {
    case 'effect':
      return effectName(change.effect)
    case 'stopped':
    case 'deleted':
    case 'layerAdded':
    case 'layerChanged':
    case 'layerRemoved':
      return t(`activity.${change.kind}`, { effect: effectName(change.effect) })
    case 'back':
      return change.effect === null
        ? t('activity.backToLighting')
        : t('activity.back', { effect: effectName(change.effect) })
    case 'scene':
      return t('activity.scene', { name: change.name })
    case 'brightness':
      // A percentage, as the slider shows it.
      return t('activity.brightness', {
        n: Math.round((change.level / BRIGHTNESS_DEFAULT) * 100),
      })
    case 'output':
      return change.on ? t('activity.outputOn') : t('activity.outputOff')
    default:
      return t(`activity.${change.kind}`)
  }
}

/** Who or what changed it. A rule nobody named goes by the effect it shows. */
export function causeText(cause: ActivityCause, effectName: (key: string) => string): string {
  switch (cause.kind) {
    case 'window':
      return t('activity.byWindow')
    case 'tray':
      return t('activity.byTray')
    case 'resumed':
      return t('activity.byResumed')
    case 'assistant':
      return showsSomething(cause.name) ? apartName(cause.name) : t('assistantRequest.anAssistant')
    case 'rule': {
      const rule = cause.name || effectName(cause.effect)
      if (cause.part === 'tried') return t('activity.byTry', { rule })
      if (cause.part === 'ended') return t('activity.byEnd', { rule })
      return cause.signal === undefined
        ? t('activity.byRule', { rule })
        : t('activity.bySignal', { rule, signal: cause.signal })
    }
  }
}

/**
 * The rule a line opens in *Automations* (#543): the one that made the change,
 * by its id, since two may share a name or an effect. `null` for another cause,
 * and for a rule deleted since.
 */
export function ruleToOpen(cause: ActivityCause, rules: readonly unknown[]): string | null {
  if (cause.kind !== 'rule') return null
  return rules.some((rule) => editable(rule) && rule.id === cause.rule) ? cause.rule : null
}

/** The time of a change, with its day when it is not today's: Candeo runs for days. */
export function whenText(at: number, now: number, language: string): string {
  const day = (ms: number) => new Date(ms).toDateString()
  return new Intl.DateTimeFormat(language, {
    ...(day(at) === day(now) ? {} : { day: 'numeric', month: 'short' }),
    // As the other times of the interface, in every language.
    hourCycle: 'h23',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  }).format(at)
}
