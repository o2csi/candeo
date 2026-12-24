/**
 * What rules add over a device, as the Effects tab lists it above the device's
 * own layers (`docs/design/composition.md` §3.6): one line for each rule that
 * draws over it, which opens the rule where it is changed. They are not rows of
 * the stack: nothing moves, removes or counts them.
 */

import type { OverlayStatus, Rule } from '../api/candeo'
import type { DeviceRef } from '../api/types'
import { t } from '../i18n'
import { setOnItsCard } from './games'
import { placeOf, type Place } from './place'
import { editable, ruleEffect, switchedOn } from './rules'

export interface RuleLine {
  rule: Rule
  /** Its name, or its effect's when it has none. */
  name: string
  place: Place
  /**
   * `drawn` now; `waiting` for an effect Candeo draws, its time come; `idle`
   * otherwise.
   */
  state: 'drawn' | 'waiting' | 'idle'
  /** The screen that changes it. */
  opens: 'games' | 'automations'
}

/**
 * The lines of a device, the rules in their order. `games` is whether the Games
 * tab shows: without it, a game's rule is changed in Automations.
 */
export function ruleLines(
  rules: readonly unknown[],
  device: DeviceRef,
  overlays: readonly OverlayStatus[],
  effectName: (id: string) => string,
  games: boolean,
): RuleLine[] {
  return rules
    .filter(editable)
    .filter((r) => r.layer && r.devices.some((d) => d.vid === device.vid && d.pid === device.pid))
    .map((rule) => ({ rule, listed: overlays.find((o) => o.rule === rule.id) }))
    // One switched off shows while it is tried.
    .filter(({ rule, listed }) => switchedOn(rule) || listed)
    .map(({ rule, listed }) => {
      return {
        rule,
        name: rule.name || effectName(ruleEffect(rule).effect),
        place: placeOf(rule),
        state: listed ? (listed.drawn ? 'drawn' : 'waiting') : 'idle',
        opens: games && setOnItsCard(rules, rule) ? 'games' : 'automations',
      }
    })
}

/** What a rule does to a device that is not selected: *Clock adds a layer*. */
export function overlaySentence(overlay: OverlayStatus, effectName: (id: string) => string): string {
  const rule = overlay.name || effectName(overlay.effect)
  return overlay.drawn ? t('effects.overlayDrawn', { rule }) : t('effects.overlayWaiting', { rule })
}
