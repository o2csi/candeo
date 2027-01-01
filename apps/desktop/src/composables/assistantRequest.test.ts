import { afterEach, describe, expect, it, vi } from 'vitest'
import type { ParamSpec } from '@candeo/effects-api'

vi.mock('../api/candeo', () => ({ systemOffers: vi.fn() }))

import type { AskedChange, AskedSetting } from '../api/candeo'
import { showIn } from '../i18n'
import { said, type SaidRequest } from './assistantRequest'

const named = (key: string) => key.replace(/^\w+:/, '')

/** What someone reads: names are kept apart with marks that show nothing. */
function read<T>(value: T): T {
  return JSON.parse(JSON.stringify(value).replace(/[\u2068\u2069]/g, '')) as T
}

const ask = (change: AskedChange, assistant = 'Claude Code'): SaidRequest =>
  read(said({ id: 1, assistant, change, drawing: null }, named))

const speed: ParamSpec = { kind: 'number', label: { en: 'Speed', fr: 'Vitesse' }, min: 0, max: 9, default: 1 }
const set = (part: Partial<AskedSetting> = {}): AskedSetting => ({
  name: 'speed',
  spec: speed,
  value: 3,
  follows: null,
  ...part,
})

const apply = {
  kind: 'applyEffect',
  device: 'Razer DeathStalker V2 Pro',
  region: null,
  effect: 'user:Rain',
  replaces: null,
  rule: null,
  othersReturn: false,
  preset: null,
  settings: [],
} as const satisfies AskedChange

const stop = {
  kind: 'stopEffect',
  device: 'Alienware m18 R1',
  region: null,
  effect: 'user:Rain',
  rule: null,
  forgets: null,
  othersReturn: false,
} as const satisfies AskedChange

const replaceEffect = {
  kind: 'replaceEffect',
  effect: 'user:Rain',
  uses: [],
  source: 'export default 1\n',
} as const satisfies AskedChange

const deleteEffect = {
  kind: 'deleteEffect',
  effect: 'user:Rain',
  uses: [],
  presets: [],
  savedLayers: [],
  keptSettings: false,
} as const satisfies AskedChange

const replacePreset = {
  kind: 'replacePreset',
  effect: 'user:Rain',
  preset: 'Calm',
  changes: [],
} as const satisfies AskedChange

const deletePreset = {
  kind: 'deletePreset',
  effect: 'user:Rain',
  preset: 'Calm',
} as const satisfies AskedChange

const everyUse = [
  { kind: 'applied', device: 'Alienware m18 R1', region: { en: 'Ring', fr: 'Anneau' } },
  { kind: 'layer', device: 'Alienware m18 R1', region: null },
  { kind: 'runs', device: 'Alienware m18 R1', region: null },
  { kind: 'rule', name: 'Doorbell' },
  { kind: 'rule', name: '' },
  { kind: 'ruleLayer', name: 'Match' },
  { kind: 'ruleLayer', name: ' ' },
] as const

afterEach(() => showIn('en'))

describe('applying an effect', () => {
  it('says the effect and the device, and nothing that does not happen', () => {
    expect(ask(apply)).toEqual({
      title: 'Apply an effect?',
      assistant: 'Claude Code',
      sentences: ['“Rain” starts on Razer DeathStalker V2 Pro.'],
      final: false,
      uses: [],
      goes: [],
      settings: null,
      changes: [],
      code: null,
      action: 'Apply',
      lights: true,
    })
    showIn('fr')
    expect(ask(apply)).toEqual({
      title: 'Appliquer un effet ?',
      assistant: 'Claude Code',
      sentences: ['« Rain » démarre sur Razer DeathStalker V2 Pro.'],
      final: false,
      uses: [],
      goes: [],
      settings: null,
      changes: [],
      code: null,
      action: 'Appliquer',
      lights: true,
    })
  })

  it('says the region, the effect replaced, the rule ended and the other regions', () => {
    const change: AskedChange = {
      ...apply,
      region: { en: 'Ring', fr: 'Anneau' },
      replaces: 'shipped:Aurora',
      rule: { name: 'Doorbell', effect: 'shipped:Flash' },
      othersReturn: true,
    }
    expect(ask(change).sentences).toEqual([
      '“Rain” starts on Razer DeathStalker V2 Pro · Ring.',
      'It replaces “Aurora”.',
      'What a rule shows there ends: Rule “Doorbell”.',
      'The other regions go back to their own effects, those that can still start.',
    ])
    showIn('fr')
    expect(ask(change)).toMatchObject({
      title: 'Appliquer un effet ?',
      action: 'Appliquer',
      sentences: [
        '« Rain » démarre sur Razer DeathStalker V2 Pro · Anneau.',
        'Il remplace « Aurora ».',
        "Ce qu'une règle y montre prend fin : Règle « Doorbell ».",
        'Les autres régions reprennent leur propre effet, si celui-ci peut encore démarrer.',
      ],
    })
  })

  it('names a rule nobody named by the effect it shows', () => {
    const rule = { name: ' ', effect: 'shipped:Flash' }
    expect(ask({ ...apply, rule }).sentences[1]).toBe('What a rule shows there ends: Rule “Flash”.')
  })

  it('writes by number what draws nothing in a text', () => {
    const value = (text: string) =>
      ask({ ...apply, settings: [set({ name: 'words', spec: null, value: text })] }).settings?.rows[0]
        .value
    expect(
      ['A B', 'A  B', ' A', 'A ', 'A\u00a0B', 'A\u200bB', 'A\nB', 'A\u202eB', 'A⟨B', ''].map(value),
    ).toEqual([
      'A B',
      'A ⟨U+0020⟩B',
      '⟨U+0020⟩A',
      'A⟨U+0020⟩',
      'A⟨U+00A0⟩B',
      'A⟨U+200B⟩B',
      'A⟨U+000A⟩B',
      'A⟨U+202E⟩B',
      'A⟨U+27E8⟩B',
      '',
    ])
  })

  it('says the preset and each setting that departs: its value and what it follows', () => {
    const colour: ParamSpec = { kind: 'color', label: 'Colour', default: { r: 0, g: 0, b: 0 } }
    const mode: ParamSpec = {
      kind: 'choice',
      label: 'Mode',
      options: ['calm', { value: 'wild', label: { en: 'Wild', fr: 'Déchaîné' } }],
      default: 'calm',
    }
    const change: AskedChange = {
      ...apply,
      preset: 'Evening',
      settings: [
        set({ follows: 'sound:bass' }),
        set({ follows: 'system:cpu' }),
        set({ follows: 'signal:door' }),
        set({ name: 'colour', spec: colour, value: { r: 255, g: 8, b: 0 } }),
        set({ name: 'mode', spec: mode, value: 'wild' }),
        set({ name: 'back', spec: { kind: 'boolean', label: 'Back', default: false }, value: true }),
        set({ name: 'words', spec: null, value: 'hello' }),
      ],
    }
    expect(ask(change).settings).toEqual({
      title: 'Settings',
      preset: 'Preset “Evening”',
      rows: [
        { label: 'Speed', value: '3', colour: null, follows: 'follows Bass' },
        { label: 'Speed', value: '3', colour: null, follows: 'follows CPU load' },
        { label: 'Speed', value: '3', colour: null, follows: 'follows the signal “door”' },
        { label: 'Colour', value: '#ff0800', colour: '#ff0800', follows: null },
        { label: 'Mode', value: 'Wild', colour: null, follows: null },
        { label: 'Back', value: 'on', colour: null, follows: null },
        { label: 'words', value: 'hello', colour: null, follows: null },
      ],
    })
    showIn('fr')
    expect(ask(change).settings).toMatchObject({
      title: 'Réglages',
      preset: 'Préréglage « Evening »',
      rows: [
        { label: 'Vitesse', value: '3', follows: 'suit Graves' },
        { label: 'Vitesse', value: '3', follows: 'suit Charge du processeur' },
        { label: 'Vitesse', value: '3', follows: 'suit le signal « door »' },
        { value: '#ff0800', colour: '#ff0800', follows: null },
        { value: 'Déchaîné', follows: null },
        { value: 'activé', follows: null },
        { value: 'hello', follows: null },
      ],
    })
  })
})

describe('stopping an effect', () => {
  it('says the effect and the device alone', () => {
    expect(ask(stop)).toMatchObject({
      title: 'Stop an effect?',
      sentences: ['“Rain” stops on Alienware m18 R1.'],
      final: false,
      settings: null,
      action: 'Stop',
      lights: true,
    })
    showIn('fr')
    expect(ask(stop)).toMatchObject({
      title: 'Arrêter un effet ?',
      sentences: ["« Rain » s'arrête sur Alienware m18 R1."],
      action: 'Arrêter',
    })
  })

  it('says the region, the rule ended, and the applied effect that will not come back', () => {
    const change: AskedChange = {
      ...stop,
      region: { en: 'Ring', fr: 'Anneau' },
      rule: { name: 'Doorbell', effect: 'user:Rain' },
      forgets: 'shipped:Aurora',
      othersReturn: true,
    }
    expect(ask(change).sentences).toEqual([
      '“Rain” stops on Alienware m18 R1 · Ring.',
      'What a rule shows there ends: Rule “Doorbell”.',
      '“Aurora”, applied there, does not come back.',
      'The other regions go back to their own effects, those that can still start.',
    ])
    showIn('fr')
    expect(ask(change)).toMatchObject({
      title: 'Arrêter un effet ?',
      action: 'Arrêter',
      sentences: [
        "« Rain » s'arrête sur Alienware m18 R1 · Anneau.",
        "Ce qu'une règle y montre prend fin : Règle « Doorbell ».",
        '« Aurora », appliqué à cet endroit, ne revient pas.',
        'Les autres régions reprennent leur propre effet, si celui-ci peut encore démarrer.',
      ],
    })
  })
})

describe('replacing an effect', () => {
  it('says it is final, where the effect is used, and shows the new code', () => {
    expect(ask(replaceEffect)).toMatchObject({
      title: 'Replace an effect?',
      sentences: ['The code of “Rain” is replaced.'],
      final: true,
      uses: [],
      code: 'export default 1\n',
      action: 'Replace',
      lights: false,
    })
    showIn('fr')
    expect(ask(replaceEffect).uses).toEqual([])
    showIn('en')
    expect(ask({ ...replaceEffect, uses: [...everyUse] }).uses).toEqual([
      'Applied on Alienware m18 R1 · Ring',
      'In a layer on Alienware m18 R1',
      'Running on Alienware m18 R1',
      'Rule “Doorbell”',
      'A rule without a name',
      'Layer of the rule “Match”',
      'Layer of a rule without a name',
    ])
    showIn('fr')
    expect(ask({ ...replaceEffect, uses: [...everyUse] })).toMatchObject({
      title: 'Remplacer un effet ?',
      sentences: ['Le code de « Rain » est remplacé.'],
      uses: [
        'Appliqué sur Alienware m18 R1 · Anneau',
        'Dans un calque sur Alienware m18 R1',
        'En cours sur Alienware m18 R1',
        'Règle « Doorbell »',
        'Une règle sans nom',
        'Calque de la règle « Match »',
        "Calque d'une règle sans nom",
      ],
      action: 'Remplacer',
    })
  })

  it('writes by its number a character that would reorder the code', () => {
    const source = 'if (ok /* \u202e } \u2066 */) {}\n'
    expect(ask({ ...replaceEffect, source }).code).toBe('if (ok /* ⟨U+202E⟩ } ⟨U+2066⟩ */) {}\n')
  })
})

describe('deleting an effect', () => {
  it('says nothing goes with it when nothing does', () => {
    expect(ask(deleteEffect)).toMatchObject({
      title: 'Delete an effect?',
      sentences: ['“Rain” is deleted.'],
      final: true,
      uses: [],
      goes: [],
      action: 'Delete',
      lights: false,
    })
    showIn('fr')
    expect(ask(deleteEffect)).toMatchObject({
      sentences: ['« Rain » est supprimé.'],
      uses: [],
      goes: [],
    })
  })

  it('says what goes with it, and that rules stay', () => {
    const change: AskedChange = {
      ...deleteEffect,
      uses: [{ kind: 'rule', name: 'Doorbell' }],
      presets: ['Calm', 'Storm'],
      savedLayers: ['Top row'],
      keptSettings: true,
    }
    expect(ask(change)).toMatchObject({
      sentences: ['“Rain” is deleted.', 'The rules that name it stay, and show nothing.'],
      uses: ['Rule “Doorbell”'],
      goes: [
        'Preset “Calm”',
        'Preset “Storm”',
        'Saved layer “Top row”',
        'The settings kept for it',
      ],
    })
    showIn('fr')
    expect(ask(change)).toMatchObject({
      title: 'Supprimer un effet ?',
      sentences: ['« Rain » est supprimé.', 'Les règles qui le nomment restent, et ne montrent rien.'],
      uses: ['Règle « Doorbell »'],
      goes: [
        'Préréglage « Calm »',
        'Préréglage « Storm »',
        'Calque enregistré « Top row »',
        'Les réglages gardés pour lui',
      ],
      action: 'Supprimer',
    })
  })
})

describe('replacing a preset', () => {
  it('says each setting before and after, its value and what it follows', () => {
    const change: AskedChange = {
      ...replacePreset,
      changes: [
        { before: set(), after: set({ value: 5 }) },
        { before: set({ follows: 'signal:door' }), after: set({ value: 5, follows: 'signal:door' }) },
        { before: set({ follows: 'sound:bass' }), after: set({ follows: 'signal:door' }) },
      ],
    }
    const held = { colour: null, follows: null }
    const door = { colour: null, follows: 'follows the signal “door”' }
    expect(ask(change)).toMatchObject({
      title: 'Replace a preset?',
      sentences: ['The preset “Calm” of “Rain” is replaced.'],
      final: true,
      changes: [
        { label: 'Speed', before: { ...held, value: '3' }, after: { ...held, value: '5' } },
        { label: 'Speed', before: { ...door, value: '3' }, after: { ...door, value: '5' } },
        { label: 'Speed', before: { value: '3', follows: 'follows Bass' }, after: { ...door, value: '3' } },
      ],
      action: 'Replace',
      lights: false,
    })
    showIn('fr')
    expect(ask(change)).toMatchObject({
      title: 'Remplacer un préréglage ?',
      sentences: ['Le préréglage « Calm » de « Rain » est remplacé.'],
      changes: [
        { label: 'Vitesse', before: { value: '3' }, after: { value: '5' } },
        { label: 'Vitesse', before: { value: '3' }, after: { value: '5' } },
        {
          label: 'Vitesse',
          before: { value: '3', follows: 'suit Graves' },
          after: { value: '3', follows: 'suit le signal « door »' },
        },
      ],
      action: 'Remplacer',
    })
  })

  it('never shows two different texts the same', () => {
    const word = (value: string) => set({ name: 'words', spec: null, value })
    const shown = (before: string, after: string) =>
      ask({ ...replacePreset, changes: [{ before: word(before), after: word(after) }] }).changes.map(
        (row) => [row.before.value, row.after.value],
      )
    expect(shown('A B', 'A  B')).toEqual([['A B', 'A ⟨U+0020⟩B']])
    expect(shown('A\u200bB', 'A⟨U+200B⟩B')).toEqual([['A⟨U+200B⟩B', 'A⟨U+27E8⟩U+200B⟩B']])
  })
})

describe('deleting a preset', () => {
  it('names the preset and its effect', () => {
    expect(ask(deletePreset)).toMatchObject({
      title: 'Delete a preset?',
      sentences: ['The preset “Calm” of “Rain” is deleted.'],
      final: true,
      action: 'Delete',
      lights: false,
    })
    showIn('fr')
    expect(ask(deletePreset)).toMatchObject({
      title: 'Supprimer un préréglage ?',
      sentences: ['Le préréglage « Calm » de « Rain » est supprimé.'],
      action: 'Supprimer',
    })
  })
})

describe('names', () => {
  it('says an assistant when the name given shows nothing', () => {
    expect(ask(deletePreset, '').assistant).toBe('An assistant')
    expect(ask(deletePreset, ' \u200b\u202e\u3164').assistant).toBe('An assistant')
    showIn('fr')
    expect(ask(deletePreset, '').assistant).toBe('Un assistant')
  })

  it('keeps each name apart, without the directions it holds', () => {
    const request = said(
      {
        id: 1,
        assistant: 'Cla\u202eude',
        change: { ...deletePreset, preset: 'Calm\u2069\u202e' },
        drawing: null,
      },
      named,
    )
    expect(request.assistant).toBe('\u2068Claude\u2069')
    expect(request.sentences).toEqual([
      'The preset “\u2068Calm\u2069” of “\u2068Rain\u2069” is deleted.',
    ])
  })
})
