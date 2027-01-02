import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('../api/candeo', () => ({ BRIGHTNESS_DEFAULT: 255 }))

import { showIn } from '../i18n'
import { causeText, changeText, ruleToOpen, whenText } from './activity'
import { blankRule } from './rules'

const named = (key: string) => key.replace(/^\w+:/, '')

afterEach(() => showIn('en'))

describe('what changed', () => {
  it('names the effect, and what happened to it', () => {
    const said = (kind: 'effect' | 'stopped' | 'deleted' | 'layerAdded' | 'layerChanged' | 'layerRemoved') =>
      changeText({ kind, effect: 'shipped:Clock' }, named)
    expect(said('effect')).toBe('Clock')
    expect(said('stopped')).toBe('Clock stopped')
    expect(said('deleted')).toBe('Clock deleted')
    expect(said('layerAdded')).toBe('Layer Clock added')
    expect(said('layerChanged')).toBe('Layer Clock changed')
    expect(said('layerRemoved')).toBe('Layer Clock removed')
  })

  it('says what the device goes back to, when one effect names it', () => {
    expect(changeText({ kind: 'back', effect: 'shipped:Aurora' }, named)).toBe('Back to Aurora')
    expect(changeText({ kind: 'back', effect: null }, named)).toBe('Back to your lighting')
    // A name that reads like an effect's key, or like markup, stays a name.
    expect(changeText({ kind: 'scene', name: 'user:<b>x</b>' }, named)).toBe('Lighting “user:<b>x</b>”')
  })

  it('gives the brightness as the slider does', () => {
    expect(changeText({ kind: 'brightness', level: 102 }, named)).toBe('Brightness 40%')
  })

  it('has words for every other change', () => {
    const said = (['layersReordered', 'split', 'whole', 'controlled', 'released'] as const).map((kind) =>
      changeText({ kind }, named),
    )
    expect(said).toEqual([
      'Layers reordered',
      'Split into regions',
      'Whole again',
      'Controlled',
      'Released',
    ])
    expect(changeText({ kind: 'output', on: true }, named)).toBe('Sent to the device')
    expect(changeText({ kind: 'output', on: false }, named)).toBe('No longer sent to the device')
  })
})

describe('who changed it', () => {
  it('tells someone in the window, in the notification area, and Candeo apart', () => {
    expect(causeText({ kind: 'window' }, named)).toBe('You')
    expect(causeText({ kind: 'tray' }, named)).toBe('You, from the notification area')
    expect(causeText({ kind: 'resumed' }, named)).toBe('Candeo, resuming it')
  })

  it('names an assistant, kept apart from the text around it', () => {
    expect(causeText({ kind: 'assistant', name: 'Claude Code' }, named)).toBe('\u2068Claude Code\u2069')
    expect(causeText({ kind: 'assistant', name: 'Clau\u202ede' }, named)).toBe('\u2068Claude\u2069')
    expect(causeText({ kind: 'assistant', name: ' \u200b\u202e' }, named)).toBe('An assistant')
    showIn('fr')
    expect(causeText({ kind: 'assistant', name: '' }, named)).toBe('Un assistant')
  })

  it('names a rule, by its effect when nobody named it, and its signal', () => {
    const rule = { kind: 'rule', part: 'runs', rule: 'r1', name: 'Doorbell', effect: 'shipped:Flash' } as const
    expect(causeText(rule, named)).toBe('Rule “Doorbell”')
    expect(causeText({ ...rule, name: '' }, named)).toBe('Rule “Flash”')
    expect(causeText({ ...rule, signal: 'door' }, named)).toBe('Rule “Doorbell”, on signal “door”')
    showIn('fr')
    expect(causeText(rule, named)).toBe('Règle « Doorbell »')
  })

  it('says when someone tried the rule, and when it is over', () => {
    const rule = { kind: 'rule', rule: 'r1', name: 'Doorbell', effect: 'shipped:Flash' } as const
    expect(causeText({ ...rule, part: 'tried' }, named)).toBe('You, trying the rule “Doorbell”')
    expect(causeText({ ...rule, part: 'ended' }, named)).toBe('Rule “Doorbell” ended')
    showIn('fr')
    expect(causeText({ ...rule, part: 'tried' }, named)).toBe('Vous, en essayant la règle « Doorbell »')
    expect(causeText({ ...rule, part: 'ended' }, named)).toBe('Règle « Doorbell » terminée')
  })
})

describe('the rule a line opens', () => {
  const rule = (id: string) => ({ ...blankRule(null, 'shipped:Flash'), id, name: 'Doorbell' })
  const cause = { kind: 'rule', part: 'ended', rule: 'b', name: 'Doorbell', effect: 'shipped:Flash' } as const

  it('is the one that made the change, not one of the same name', () => {
    expect(ruleToOpen(cause, [rule('a'), rule('b')])).toBe('b')
  })

  it('is none once it is deleted, unreadable, or when no rule did it', () => {
    expect(ruleToOpen(cause, [rule('a')])).toBeNull()
    expect(ruleToOpen(cause, [null, { id: 'b' }])).toBeNull()
    expect(ruleToOpen({ kind: 'window' }, [rule('b')])).toBeNull()
  })
})

describe('when', () => {
  const at = new Date(2026, 11, 24, 18, 0, 5).getTime()

  it('is the time today, and the day with it otherwise', () => {
    expect(whenText(at, at + 60_000, 'fr')).toBe('18:00:05')
    expect(whenText(at, at + 60_000, 'en')).toBe('18:00:05')
    expect(whenText(at, at + 24 * 3_600_000, 'fr')).toBe('24 déc., 18:00:05')
  })
})
