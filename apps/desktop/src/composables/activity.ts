/**
 * The last changes to the lighting, in words (#427): what changed on a device,
 * and who or which rule did it.
 *
 * Pure, so each phrasing is tested without a device or a rule.
 */

import { BRIGHTNESS_DEFAULT, type ActivityCause, type ActivityChange } from '../api/candeo'
import { t } from '../i18n'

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
      return t(`automations.recent.${change.kind}`, { effect: effectName(change.effect) })
    case 'back':
      return change.effect === null
        ? t('automations.recent.backToLighting')
        : t('automations.recent.back', { effect: effectName(change.effect) })
    case 'brightness':
      // A percentage, as the slider shows it.
      return t('automations.recent.brightness', {
        n: Math.round((change.level / BRIGHTNESS_DEFAULT) * 100),
      })
    case 'output':
      return change.on ? t('automations.recent.outputOn') : t('automations.recent.outputOff')
    default:
      return t(`automations.recent.${change.kind}`)
  }
}

/** Who or what changed it. A rule nobody named goes by the effect it shows. */
export function causeText(cause: ActivityCause, effectName: (key: string) => string): string {
  switch (cause.kind) {
    case 'window':
      return t('automations.recent.byWindow')
    case 'tray':
      return t('automations.recent.byTray')
    case 'resumed':
      return t('automations.recent.byResumed')
    case 'rule': {
      const rule = cause.name || effectName(cause.effect)
      if (cause.part === 'tried') return t('automations.recent.byTry', { rule })
      if (cause.part === 'ended') return t('automations.recent.byEnd', { rule })
      return cause.signal === undefined
        ? t('automations.recent.byRule', { rule })
        : t('automations.recent.bySignal', { rule, signal: cause.signal })
    }
  }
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
