/**
 * What an assistant asks to change, in words (#386, `docs/design/mcp-server.md`
 * §4.5): the dialog that asks is made of this.
 *
 * Pure, so each sentence is tested in both languages without a window. A
 * sentence is one entry of the catalogs, never pieces joined; the names in it
 * are kept apart from it (`shownNames.ts`).
 */

import type { ParamSpec, ParamValue, Text } from '@candeo/effects-api'

import type { AskedSetting, AskedUse, McpRequest } from '../api/candeo'
import { t } from '../i18n'
import { localized } from '../i18n/text'
import { boundSignal, boundSound, boundSystem, SOUND_LABELS } from './bindings'
import { apartName, codeToRead, exactText, showsSomething } from './shownNames'
import { SYSTEM_LABELS } from './systemSources'

/** A setting's value, its colour to draw beside it, and what it follows. */
export interface SaidValue {
  value: string
  /** `rgb(…)`, for a colour alone. */
  colour: string | null
  follows: string | null
}

export interface SaidRequest {
  title: string
  /** Who asks. */
  assistant: string
  /** What changes, and what else does, one sentence each. */
  sentences: string[]
  /** *This cannot be undone.* */
  final: boolean
  /** Where the effect is used; empty for none. */
  uses: string[]
  /** What is deleted with it; empty for nothing. */
  goes: string[]
  /** The settings it starts with, `null` when nothing departs from the effect's own. */
  settings: { title: string; preset: string | null; rows: ({ label: string } & SaidValue)[] } | null
  /** The settings that change, before and after. */
  changes: { label: string; before: SaidValue; after: SaidValue }[]
  /** The new code. */
  code: string | null
  /** The verb of the button that agrees. */
  action: string
  /** Whether *Do not ask again* applies. */
  lights: boolean
}

type Named = (key: string) => string

function placeOf(device: string, region: Text | null): string {
  return region === null
    ? apartName(device)
    : t('effects.regionOfDevice', {
        device: apartName(device),
        region: apartName(localized(region)),
      })
}

function ruleOf(rule: { name: string; effect?: string }, effectName: Named): string {
  if (showsSomething(rule.name)) return t('assistantRequest.rule', { rule: apartName(rule.name) })
  // As the activity names it: by the effect it shows.
  return rule.effect === undefined
    ? t('assistantRequest.unnamedRule')
    : t('assistantRequest.rule', { rule: apartName(effectName(rule.effect)) })
}

function useOf(use: AskedUse): string {
  switch (use.kind) {
    case 'applied':
    case 'layer':
    case 'runs':
      return t(`assistantRequest.use.${use.kind}`, { place: placeOf(use.device, use.region) })
    case 'rule':
      return ruleOf(use, String)
    case 'ruleLayer':
      return showsSomething(use.name)
        ? t('assistantRequest.use.ruleLayer', { rule: apartName(use.name) })
        : t('assistantRequest.use.unnamedRuleLayer')
  }
}

/** The name of what a setting follows, never what a signal holds. */
function sourceOf(source: string): string {
  const sound = boundSound(source)
  if (sound !== null) return t(SOUND_LABELS[sound])
  const system = boundSystem(source)
  if (system !== null) return t(SYSTEM_LABELS[system])
  return t('assistantRequest.signal', { signal: apartName(boundSignal(source) ?? source) })
}

function hex(n: number): string {
  return Math.min(255, Math.max(0, Math.round(n)))
    .toString(16)
    .padStart(2, '0')
}

function valueOf(spec: ParamSpec | null, value: ParamValue | null): SaidValue {
  const said = (text: string, colour: string | null = null) => ({
    value: text,
    colour,
    follows: null,
  })
  if (value === null) return said('')
  if (typeof value === 'object') {
    const { r, g, b } = value
    const colour = `#${hex(r)}${hex(g)}${hex(b)}`
    return said(colour, colour)
  }
  if (typeof value === 'boolean') {
    return said(value ? t('effects.params.on') : t('effects.params.off'))
  }
  if (spec?.kind === 'choice') {
    const option = spec.options.find((o) => typeof o !== 'string' && o.value === value)
    const label = typeof option === 'object' ? localized(option.label) : String(value)
    return said(apartName(label))
  }
  return said(typeof value === 'string' ? exactText(value) : String(value))
}

function settingOf(setting: AskedSetting): SaidValue {
  return {
    ...valueOf(setting.spec, setting.value),
    follows:
      setting.follows === null
        ? null
        : t('assistantRequest.follows', { source: sourceOf(setting.follows) }),
  }
}

function labelOf(setting: AskedSetting): string {
  return apartName(localized(setting.spec?.label) || setting.name)
}

/** What the dialog says. `effectName` names an effect from its key. */
export function said(request: McpRequest, effectName: Named): SaidRequest {
  const change = request.change
  const effect = apartName(effectName(change.effect))
  const base: SaidRequest = {
    title: t(`assistantRequest.${change.kind}.title`),
    assistant: showsSomething(request.assistant)
      ? apartName(request.assistant)
      : t('assistantRequest.anAssistant'),
    sentences: [],
    final: true,
    uses: [],
    goes: [],
    settings: null,
    changes: [],
    code: null,
    action: t(`assistantRequest.${change.kind}.action`),
    lights: false,
  }
  switch (change.kind) {
    case 'applyEffect': {
      const sentences = [
        t('assistantRequest.applyEffect.what', {
          effect,
          place: placeOf(change.device, change.region),
        }),
      ]
      if (change.replaces !== null) {
        const replaced = apartName(effectName(change.replaces))
        sentences.push(t('assistantRequest.applyEffect.replaces', { effect: replaced }))
      }
      if (change.rule) {
        sentences.push(t('assistantRequest.ruleEnds', { rule: ruleOf(change.rule, effectName) }))
      }
      if (change.othersReturn) sentences.push(t('assistantRequest.othersReturn'))
      const rows = change.settings.map((s) => ({ label: labelOf(s), ...settingOf(s) }))
      const preset =
        change.preset === null
          ? null
          : t('assistantRequest.preset', { preset: apartName(change.preset) })
      return {
        ...base,
        sentences,
        final: false,
        settings:
          rows.length === 0 && preset === null
            ? null
            : { title: t('assistantRequest.settings'), preset, rows },
        lights: true,
      }
    }
    case 'stopEffect': {
      const sentences = [
        t('assistantRequest.stopEffect.what', {
          effect,
          place: placeOf(change.device, change.region),
        }),
      ]
      if (change.rule) {
        sentences.push(t('assistantRequest.ruleEnds', { rule: ruleOf(change.rule, effectName) }))
      }
      if (change.forgets !== null) {
        const forgotten = apartName(effectName(change.forgets))
        sentences.push(t('assistantRequest.stopEffect.forgets', { effect: forgotten }))
      }
      if (change.othersReturn) sentences.push(t('assistantRequest.othersReturn'))
      return { ...base, sentences, final: false, lights: true }
    }
    case 'replaceEffect':
      return {
        ...base,
        sentences: [t('assistantRequest.replaceEffect.what', { effect })],
        uses: change.uses.map(useOf),
        code: codeToRead(change.source),
      }
    case 'deleteEffect': {
      const sentences = [t('assistantRequest.deleteEffect.what', { effect })]
      if (change.uses.some((use) => use.kind === 'rule' || use.kind === 'ruleLayer')) {
        sentences.push(t('assistantRequest.deleteEffect.rulesStay'))
      }
      const goes = [
        ...change.presets.map((preset) =>
          t('assistantRequest.preset', { preset: apartName(preset) }),
        ),
        ...change.savedLayers.map((layer) =>
          t('assistantRequest.deleteEffect.savedLayer', { layer: apartName(layer) }),
        ),
      ]
      if (change.keptSettings) goes.push(t('assistantRequest.deleteEffect.keptSettings'))
      return { ...base, sentences, uses: change.uses.map(useOf), goes }
    }
    case 'replacePreset':
      return {
        ...base,
        sentences: [
          t('assistantRequest.replacePreset.what', { preset: apartName(change.preset), effect }),
        ],
        changes: change.changes.map(({ before, after }) => ({
          label: labelOf(after),
          before: settingOf(before),
          after: settingOf(after),
        })),
      }
    case 'deletePreset':
      return {
        ...base,
        sentences: [
          t('assistantRequest.deletePreset.what', { preset: apartName(change.preset), effect }),
        ],
      }
  }
}
