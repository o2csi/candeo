import { describe, expect, it, vi } from 'vitest'

import type { ScenePreview } from '../api/scenes'
import {
  canApplyScene,
  canSaveScene,
  pickedScene,
  proposedScene,
  reviewItems,
  sceneFileText,
  sceneItems,
  sceneRows,
  showsScenes,
  undoFor,
  drawsNothing,
  fileReviews,
} from './scenes'

const base = { kind: 'base' } as const
const layer = { kind: 'layer', id: 'l1' } as const
const keyboard = { vid: 1, pid: 2 }
const missing = { code: 'sceneEffectMissing', params: { name: 'Rain' } }
const named = (key: string) => key.replace('user:', '')

describe('scenes in the gallery', () => {
  it('shows them for the base of a device, without any too', () => {
    expect(showsScenes(base, keyboard)).toBe(true)
    expect(showsScenes(layer, keyboard)).toBe(false)
    expect(showsScenes({ kind: 'new' }, keyboard)).toBe(false)
    expect(showsScenes(base, null)).toBe(false)
  })

  it('leaves the picked one on another target or on a layer', () => {
    const pick = { name: 'Calm', target: '1:2@lid' }
    expect(pickedScene(pick, '1:2@lid', base)).toBe('Calm')
    expect(pickedScene(pick, '1:2@base', base)).toBeNull()
    expect(pickedScene(pick, null, base)).toBeNull()
    expect(pickedScene(pick, '1:2@lid', layer)).toBeNull()
  })

  it('proposes a name nobody has', () => {
    const scenes = ['aurora', 'Aurora (2)'].map((name) => ({ name, effect: 'user:x', layers: 0 }))
    expect(proposedScene('Rain', scenes)).toBe('Rain')
    expect(proposedScene('Aurora', scenes)).toBe('Aurora (3)')
    // Never half of a character.
    const long = `${'x'.repeat(63)}🌊`
    expect(proposedScene(long, [])).toBe('x'.repeat(63))
    expect(proposedScene(long, [{ name: 'x'.repeat(63), effect: 'user:x', layers: 0 }])).toBe(
      `${'x'.repeat(60)} (2)`,
    )
  })
})

describe("a scene's file", () => {
  const file = (bytes: Uint8Array, size = bytes.length) => ({
    size,
    arrayBuffer: vi.fn(async () => bytes.slice().buffer),
  })

  it('reads one of 1 MiB, and refuses a larger one unread', async () => {
    expect(await sceneFileText(file(new TextEncoder().encode('été'), 1_048_576))).toBe('été')
    const large = file(new Uint8Array(), 1_048_577)
    await expect(sceneFileText(large)).rejects.toEqual({ code: 'sceneFileTooLarge', params: {} })
    expect(large.arrayBuffer).not.toHaveBeenCalled()
  })

  it('refuses what is not UTF-8', async () => {
    // An `é` of Latin-1.
    const latin = file(new Uint8Array([0x22, 0xe9, 0x22]))
    await expect(sceneFileText(latin)).rejects.toEqual({ code: 'sceneFileInvalid', params: {} })
  })

  it('leaves out a byte order mark', async () => {
    expect(await sceneFileText(file(new Uint8Array([0xef, 0xbb, 0xbf, 0x7b, 0x7d])))).toBe('{}')
  })

  /** A file whose reading ends when told to. */
  function slow(text: string) {
    let end = () => {}
    const bytes = new TextEncoder().encode(text)
    const arrayBuffer = () =>
      new Promise<ArrayBuffer>((resolve) => (end = () => resolve(bytes.slice().buffer)))
    return { chosen: { size: bytes.length, arrayBuffer }, end: () => end() }
  }
  const brought = (name: string) => ({ name, base: { effect: 'user:Rain' }, layers: [] })

  it('reviews the last one chosen, with its own text, when the first is read last', async () => {
    const read = fileReviews(async (text) => brought(text))
    const [a, b] = [slow('a'), slow('b')]
    const [first, second] = [read(a.chosen), read(b.chosen)]
    b.end()
    expect(await second).toEqual({ text: 'b', review: brought('b') })
    a.end()
    expect(await first).toBeNull()
  })

  it('reviews the last one chosen when the first answer comes last, refused or not', async () => {
    for (const refused of [false, true]) {
      const answers = new Map<string, () => void>()
      const read = fileReviews(
        (text) =>
          new Promise((resolve, reject) =>
            answers.set(text, () =>
              refused && text === 'a' ? reject(new Error(text)) : resolve(brought(text)),
            ),
          ),
      )
      const files = ['a', 'b'].map((text) => read(file(new TextEncoder().encode(text))))
      await vi.waitFor(() => expect(answers.size).toBe(2))
      // While the second is still under review, the first says nothing.
      answers.get('a')?.()
      expect(await files[0]).toBeNull()
      answers.get('b')?.()
      expect(await files[1]).toEqual({ text: 'b', review: brought('b') })
    }
  })

  it('says why the last one is refused', async () => {
    const read = fileReviews(() => Promise.reject(new Error('refused')))
    await expect(read(file(new Uint8Array()))).rejects.toThrow('refused')
  })

  it('says what it brings, and what is wrong here', () => {
    const items = reviewItems(
      {
        name: 'calm',
        renamed: 'calm (2)',
        base: { effect: 'user:Rain', reason: missing },
        layers: [{ effect: 'shipped:Rain' }, { effect: 'user:Snow' }],
      },
      (key) => key.replace(/^\w+:/, ''),
    )
    expect(items).toEqual([
      { label: 'Name', value: 'calm', note: '“calm” is taken: it will be called “calm (2)”.' },
      {
        label: 'Effect',
        value: 'Rain (one of your effects)',
        note: 'The effect “Rain” is no longer in the library.',
        left: true,
      },
      { label: 'Layer 1', value: 'Rain' },
      { label: 'Layer 2', value: 'Snow (one of your effects)' },
    ])
  })
})

describe('the buttons', () => {
  it('saves what is applied, and nothing else', () => {
    const shown = { selection: base, picked: null, hardware: false, applied: true }
    expect(canSaveScene(shown)).toBe(true)
    // Another effect previewed, or no base.
    expect(canSaveScene({ ...shown, applied: false })).toBe(false)
    expect(canSaveScene({ ...shown, picked: 'Calm' })).toBe(false)
    expect(canSaveScene({ ...shown, hardware: true })).toBe(false)
    expect(canSaveScene({ ...shown, selection: layer })).toBe(false)
  })

  it('applies a scene known to run there', () => {
    const shown: ScenePreview = { name: 'Calm', effect: 'user:Rain', values: {}, bindings: {}, layers: [] }
    expect(canApplyScene('Calm', shown)).toBe(true)
    expect(canApplyScene('Calm', null)).toBe(false)
    expect(canApplyScene('Other', shown)).toBe(false)
    expect(canApplyScene('Calm', { ...shown, refused: missing })).toBe(false)
  })

  it('tells a scene nothing of which can be drawn', () => {
    const shown: ScenePreview = { name: 'Calm', effect: 'user:Wave', values: {}, bindings: {}, layers: [] }
    const left = { effect: 'user:Rain', reason: missing, missingKeys: 0 }
    const failed = { id: 'l1', effect: 'user:Rain', error: 'no', missingKeys: 0 }
    const runs = { id: 'l2', effect: 'user:Rain', missingKeys: 0 }
    expect(drawsNothing(null)).toBe(false)
    expect(drawsNothing(shown)).toBe(false)
    expect(drawsNothing({ ...shown, refused: missing })).toBe(true)
    expect(drawsNothing({ ...shown, refused: missing, layers: [left, failed] })).toBe(true)
    expect(drawsNothing({ ...shown, refused: missing, layers: [left, runs] })).toBe(false)
  })

  it('offers Undo with the target it was applied on', () => {
    const offer = { application: 3, name: 'Calm', device: keyboard, region: 'lid' }
    expect(undoFor(offer, { ...keyboard, region: 'lid' })).toBe(offer)
    expect(undoFor(offer, { ...keyboard, region: 'base' })).toBeNull()
    expect(undoFor(offer, keyboard)).toBeNull()
    expect(undoFor(null, keyboard)).toBeNull()
  })
})

describe('what a scene holds', () => {
  it('lists the layers saved, and why the others are not', () => {
    const items = sceneItems(
      { effect: 'user:Wave', layers: [{ effect: 'user:Rain', reason: missing }, { effect: 'user:Rain' }] },
      named,
    )
    expect(items).toEqual([
      { label: 'Effect', value: 'Wave, with its settings' },
      {
        label: 'Layer 1',
        value: 'Rain',
        note: 'The effect “Rain” is no longer in the library.',
        left: true,
      },
      { label: 'Layer 2', value: 'Rain' },
    ])
  })

  it('says of each layer what will not be there, the top one first', () => {
    const shown: ScenePreview = {
      name: 'Calm',
      effect: 'user:Wave',
      values: {},
      bindings: {},
      layers: [
        { effect: 'user:Rain', reason: missing, missingKeys: 1 },
        { id: 'l1', effect: 'user:Rain', missingKeys: 2 },
        { id: 'l2', effect: 'user:Rain', missingKeys: 0 },
      ],
    }
    shown.layers.push({ id: 'l3', effect: 'user:Rain', error: 'no', missingKeys: 0 })
    const running = [
      { layer: 'l1', error: null },
      { layer: 'l2', error: 'boom' },
    ]
    expect(sceneRows(shown, running, named)).toEqual([
      { n: 4, name: 'Rain', problem: 'no', note: null },
      { n: 3, name: 'Rain', problem: 'boom', note: null },
      { n: 2, name: 'Rain', problem: null, note: '2 of its keys are not on this device.' },
      { n: 1, name: 'Rain', problem: 'The effect “Rain” is no longer in the library.', note: null },
    ])
  })
})
