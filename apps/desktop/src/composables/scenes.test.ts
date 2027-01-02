import { describe, expect, it, vi } from 'vitest'

import type { ImportedScene, ScenePreview, SceneReview } from '../api/scenes'
import {
  canApplyScene,
  canSaveScene,
  keepRefusal,
  ofTheFile,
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
  sceneImports,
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
    name: 'Calm.candeo.json',
    size,
    arrayBuffer: vi.fn(async () => bytes.slice().buffer),
  })

  it('reads one of 1 MiB, and refuses a larger one unread', async () => {
    const text = `${'x'.repeat(1_048_574)}é`
    const bytes = new TextEncoder().encode(text)
    expect(bytes.length).toBe(1_048_576)
    expect((await sceneFileText(file(bytes))) === text).toBe(true)
    const large = file(new Uint8Array(), 1_048_577)
    await expect(sceneFileText(large)).rejects.toEqual({ code: 'sceneFileTooLarge', params: {} })
    expect(large.arrayBuffer).not.toHaveBeenCalled()
  })

  it('refuses what is not UTF-8', async () => {
    // An `é` of Latin-1.
    const latin = file(new Uint8Array([0x22, 0xe9, 0x22]))
    await expect(sceneFileText(latin)).rejects.toEqual({ code: 'sceneFileInvalid', params: {} })
  })

  it('says that a file could not be read, in its own words', async () => {
    const gone = { size: 1, arrayBuffer: () => Promise.reject(new DOMException('gone')) }
    await expect(sceneFileText(gone)).rejects.toEqual({ code: 'sceneFileNotRead', params: {} })
  })

  it('leaves out a byte order mark', async () => {
    expect(await sceneFileText(file(new Uint8Array([0xef, 0xbb, 0xbf, 0x7b, 0x7d])))).toBe('{}')
  })

  /** A file whose reading ends when told to. */
  function slow(text: string) {
    let end = () => {}
    let fail = () => {}
    const bytes = new TextEncoder().encode(text)
    const arrayBuffer = () =>
      new Promise<ArrayBuffer>((resolve, reject) => {
        end = () => resolve(bytes.slice().buffer)
        fail = () => reject(new Error(text))
      })
    return { chosen: { name: 'Calm.candeo.json', size: bytes.length, arrayBuffer }, end: () => end(), fail: () => fail() }
  }
  const brought = (name: string) => ({ name, base: { effect: 'user:Rain' }, layers: [] })

  it('reviews the last one chosen, with its own text, when the first is read last', async () => {
    for (const readable of [true, false]) {
      const review = vi.fn(async (text: string) => brought(text))
      const read = fileReviews(review)
      const [a, b] = [slow('a'), slow('b')]
      const [first, second] = [read(a.chosen), read(b.chosen)]
      b.end()
      expect(await second).toEqual({ text: 'b', review: brought('b') })
      if (readable) a.end()
      else a.fail()
      expect(await first).toBeNull()
      // No work for an answer nobody would see.
      expect(review.mock.calls).toEqual([['b']])
    }
  })

  it('reviews the last one chosen when the first answer comes last, refused or not', async () => {
    for (const [refused, last] of [
      [false, 'a'],
      [true, 'a'],
      [false, 'b'],
      [true, 'b'],
    ]) {
      const answers = new Map<string, () => void>()
      const read = fileReviews(
        (text) =>
          new Promise((resolve, reject) =>
            answers.set(text, () =>
              refused && text === 'a' ? reject(new Error(text)) : resolve(brought(text)),
            ),
          ),
      )
      const files: ReturnType<typeof read>[] = []
      // The second is chosen once the first is under review.
      for (const text of ['a', 'b']) {
        files.push(read(file(new TextEncoder().encode(text))))
        await vi.waitFor(() => expect(answers.has(text)).toBe(true))
      }
      const ends = [
        async () => {
          answers.get('a')?.()
          expect(await files[0]).toBeNull()
        },
        async () => {
          answers.get('b')?.()
          expect(await files[1]).toEqual({ text: 'b', review: brought('b') })
        },
      ]
      for (const end of last === 'a' ? ends.reverse() : ends) await end()
    }
  })

  /** The view, reduced to what it is told, in order. */
  function importView(target = true, review = async (text: string) => brought(text)) {
    const there = { target }
    const told: unknown[] = []
    const say =
      (what: string) =>
      (...with_: unknown[]) =>
        void told.push([what, ...with_])
    let answer = (_: ImportedScene) => {}
    const add = vi.fn((_: string, _without: readonly number[]) => new Promise<ImportedScene>((resolve) => (answer = resolve)))
    const imports = sceneImports({
      review,
      add,
      clear: say('clear'),
      show: say('show'),
      refuse: say('refuse'),
      added: say('added'),
      hasTarget: () => there.target,
      preview: say('preview'),
    })
    return { told, there, add, imports, answer: (scene: ImportedScene) => answer(scene) }
  }

  it('takes the review away as soon as another file is chosen', async () => {
    const { told, imports } = importView()
    const b = slow('b')
    await imports.choose(file(new TextEncoder().encode('a')))
    const second = imports.choose(b.chosen)
    expect(told).toEqual([['clear'], ['show', { text: 'a', review: brought('a') }], ['clear']])
    b.fail()
    await second
    expect(told[3]).toEqual([
      'refuse',
      { code: 'sceneFileNotRead', params: {} },
      'Calm.candeo.json',
    ])
  })

  it('says which file its review refused, and whether another may do', async () => {
    const invalid = { code: 'sceneFileInvalid', params: {} }
    const { told, imports } = importView(true, () => Promise.reject(invalid))
    await imports.choose(file(new TextEncoder().encode('a')))
    expect(told).toEqual([['clear'], ['refuse', invalid, 'Calm.candeo.json']])
    expect(ofTheFile(invalid)).toBe(true)
    expect(ofTheFile({ code: 'settingsUnreadable', params: {} })).toBe(false)
    expect(ofTheFile(new Error('sceneFileInvalid'))).toBe(false)
  })

  it('adds the text reviewed, and says then shows the name it took', async () => {
    const scenes = [{ name: 'Calm (2)', effect: 'user:Rain', layers: 0 }]
    for (const target of [true, false]) {
      const { told, add, imports, answer } = importView(target)
      const added = imports.add('the text', [2])
      expect(add.mock.calls).toEqual([['the text', [2]]])
      // Nothing else is taken in before the answer.
      await imports.choose(file(new TextEncoder().encode('b')))
      expect(told).toEqual([])
      answer({ name: 'Calm (2)', scenes })
      await added
      expect(told).toEqual([
        ['added', scenes, '“Calm (2)” added to Your lighting'],
        ...(target ? [['preview', 'Calm (2)']] : []),
      ])
      await imports.choose(file(new TextEncoder().encode('b')))
      expect(told[told.length - 1]).toEqual(['show', { text: 'b', review: brought('b') }])
    }
  })

  it('shows the last one chosen alone, whichever is read last', async () => {
    const both = [['clear'], ['clear']]
    const shown = ['show', { text: 'b', review: brought('b') }]
    for (const readable of [true, false]) {
      for (const firstEndsFirst of [true, false]) {
        const { told, imports } = importView()
        const [a, b] = [slow('a'), slow('b')]
        const [first, second] = [imports.choose(a.chosen), imports.choose(b.chosen)]
        const endFirst = () => (readable ? a.end() : a.fail())
        if (firstEndsFirst) {
          endFirst()
          await first
          expect(told).toEqual(both)
        }
        b.end()
        await second
        if (!firstEndsFirst) endFirst()
        await first
        expect(told).toEqual([...both, shown])
      }
    }
  })

  it('shows the last one chosen alone, whichever is answered last', async () => {
    for (const refused of [true, false]) {
      let end = () => {}
      const { told, imports } = importView(true, (text) =>
        text === 'a'
          ? new Promise((resolve, reject) => {
              end = () => (refused ? reject(new Error(text)) : resolve(brought(text)))
            })
          : Promise.resolve(brought(text)),
      )
      const under = file(new TextEncoder().encode('a'))
      const first = imports.choose(under)
      const before = end
      await vi.waitFor(() => expect(end).not.toBe(before))
      await imports.choose(file(new TextEncoder().encode('b')))
      end()
      await first
      expect(told).toEqual([['clear'], ['clear'], ['show', { text: 'b', review: brought('b') }]])
    }
  })

  it('previews nothing when the device left before the answer', async () => {
    const { told, there, imports, answer } = importView()
    const added = imports.add('the text', [2])
    there.target = false
    answer({ name: 'Calm', scenes: [] })
    await added
    expect(told).toEqual([['added', [], '“Calm” added to Your lighting']])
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
        layers: [{ effect: 'shipped:Rain' }, { effect: 'user:Snow', reason: { ...missing, params: { name: 'Snow' } } }, { effect: 'Old' }],
      },
      (key) => key.replace(/^\w+:/, ''),
      { without: [], leave: () => {} },
    )
    expect(items).toEqual([
      { label: 'Name', value: 'calm', note: '“calm” is taken: it will be called “calm (2)”.' },
      {
        label: 'Effect',
        value: 'Rain (one of your effects)',
        note: 'The effect “Rain” is no longer in the library.',
      },
      { label: 'Layer 1', value: 'Rain' },
      {
        label: 'Layer 2',
        value: 'Snow (one of your effects)',
        note: 'The effect “Snow” is no longer in the library.',
      },
      { label: 'Layer 3', value: 'Old' },
    ])
  })

  it('offers each correction, or to go without the layer', () => {
    const review: SceneReview = {
      name: 'Calm',
      base: { effect: 'shipped:Rain' },
      layers: [
        { effect: 'shipped:Rain' },
        {
          effect: 'user:Snow',
          reason: { ...missing, params: { name: 'Snow' } },
          repairs: [
            { field: 'opacity', found: '300', set: 100 },
            { field: 'blend', found: 'y'.repeat(65) },
          ],
        },
        {
          effect: 'shipped:Rain',
          repairs: [
            { field: 'floor', found: '-5', set: 0 },
            { field: 'follows', found: 'x'.repeat(1000) },
          ],
        },
      ],
    }
    const leave = vi.fn()
    const items = reviewItems(review, named, { without: [3], leave }).slice(2)
    expect(items.map(({ left, choice }) => [left ?? false, choice?.out])).toEqual([
      [false, undefined],
      // Its effect is missing, and the layer is taken in all the same.
      [false, false],
      [true, true],
    ])
    expect(items[1].choice).toMatchObject({
      wrong: ['Opacity of 300 %, outside 0 to 100', `“${'y'.repeat(64)}…” is not a blend Candeo knows`],
      fix: ['Set 100 %', 'Set Screen'],
      leave: 'Without this layer',
    })
    expect(items[2].choice).toMatchObject({
      wrong: [
        'Minimum opacity of -5 %, outside 0 to 100',
        `The opacity follows “${'x'.repeat(64)}…”, which Candeo does not know`,
      ],
      fix: ['Set the minimum to 0 %', 'Stop following it'],
    })
    items[1].choice?.choose(true)
    items[2].choice?.choose(false)
    expect(leave.mock.calls).toEqual([
      [2, true],
      [3, false],
    ])
  })

  it('marks what is left out alone, and cuts only what is too long', () => {
    const gone = { ...missing, params: { name: 'Snow' } }
    const review: SceneReview = {
      name: 'Calm',
      base: { effect: 'shipped:Rain' },
      layers: [
        { effect: 'shipped:Rain', repairs: [{ field: 'blend', found: 'later' }] },
        { effect: 'user:Snow', reason: gone, repairs: [{ field: 'follows', found: 'x'.repeat(64) }] },
      ],
    }
    const items = reviewItems(review, named, { without: [2], leave: () => {} }).slice(2)
    expect(items.map(({ left, note, choice }) => [left, note, choice?.wrong])).toEqual([
      [false, undefined, ['“later” is not a blend Candeo knows']],
      [
        true,
        'The effect “Snow” is no longer in the library.',
        [`The opacity follows “${'x'.repeat(64)}”, which Candeo does not know`],
      ],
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

  it('keeps the lighting under what a rule shows, and says why it cannot otherwise', () => {
    const shown = { hardware: false, interrupted: false, base: true }
    expect(keepRefusal(shown)).toBeNull()
    expect(keepRefusal({ ...shown, hardware: true, interrupted: true })).toBeNull()
    expect(keepRefusal({ ...shown, hardware: true })).toBe(
      'A hardware effect runs: it cannot be saved nor exported.',
    )
    expect(keepRefusal({ ...shown, base: false })).toBe(
      'No effect is applied here: apply one first.',
    )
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
