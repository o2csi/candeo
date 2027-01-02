/**
 * What the *Effects* view shows of scenes (`docs/design/scenes.md`), as
 * functions tested without the view.
 */

import { message } from '../api/journal'
import type {
  ImportedScene,
  ListedScene,
  Repair,
  SceneLayer,
  ScenePreview,
  SceneReview,
  SceneUndo,
} from '../api/scenes'
import { targetFor, targetKey, type Target } from '../api/target'
import type { Failure } from '../api/types'
import { t } from '../i18n'
import { cutName, nameTaken, SAVED_NAME_MAX, type SavedItem, type Selection } from './layers'

/** A scene picked in the gallery, for the target it was picked on. */
export interface ScenePick {
  name: string
  target: string
}

/** The picked scene's name; `null` on another target, or on a layer's row. */
export function pickedScene(
  pick: ScenePick | null,
  target: string | null,
  selection: Selection,
): string | null {
  return pick !== null && pick.target === target && selection.kind === 'base' ? pick.name : null
}

/** *Your lighting* shows for the base alone, empty too: *Import…* is in its title. */
export function showsScenes(selection: Selection, target: Target | null): boolean {
  return selection.kind === 'base' && target !== null
}

/** *Save this lighting…* saves what is applied: absent while the card shows anything else. */
export function canSaveScene(shown: {
  selection: Selection
  picked: string | null
  hardware: boolean
  applied: boolean
}): boolean {
  return shown.selection.kind === 'base' && shown.picked === null && !shown.hardware && shown.applied
}

/**
 * Why a target's lighting cannot be saved nor exported from its layers' title;
 * `null` when it can. `base` is the library effect kept for it. A hardware
 * effect a rule shows for a while hides the lighting, and does not replace it.
 */
export function keepRefusal(shown: {
  hardware: boolean
  interrupted: boolean
  base: boolean
}): string | null {
  if (shown.hardware && !shown.interrupted) return t('scenes.hardware')
  return shown.base ? null : t('errors.sceneNoBase')
}

/** Whether *Apply* sends the picked scene: once it is known to run there. */
export function canApplyScene(picked: string | null, shown: ScenePreview | null): boolean {
  return picked !== null && shown?.name === picked && shown.refused === undefined
}

/** Whether nothing of a picked scene can be drawn: its base cannot run, nor any of its layers. */
export function drawsNothing(shown: ScenePreview | null): boolean {
  return (
    shown?.refused !== undefined &&
    !shown.layers.some((l) => l.id !== undefined && l.error === undefined)
  )
}

/** The *Undo* shown with a target: its own alone. */
export function undoFor(offer: SceneUndo | null, target: Target | null): SceneUndo | null {
  if (offer === null || target === null) return null
  return targetKey(targetFor(offer.device, offer.region ?? null)) === targetKey(target) ? offer : null
}

/** The name proposed for a scene: its effect's, or the first free after it. */
export function proposedScene(effect: string, scenes: readonly ListedScene[]): string {
  const names = scenes.map((s) => s.name)
  let name = cutName(effect, SAVED_NAME_MAX)
  for (let n = 2; nameTaken(name, names); n++) {
    const suffix = ` (${n})`
    name = cutName(effect, SAVED_NAME_MAX - suffix.length) + suffix
  }
  return name
}

/** *What is saved*: the effect, then each layer, the ones left out with why. */
export function sceneItems(
  content: { effect: string; layers: readonly SceneLayer[] },
  effectName: (key: string) => string,
): SavedItem[] {
  return [
    {
      label: t('layers.save.effect'),
      value: t('layers.save.effectValue', { effect: effectName(content.effect) }),
    },
    ...content.layers.map((layer, i) => ({
      label: t('scenes.layer', { n: i + 1 }),
      value: effectName(layer.effect),
      ...(layer.reason ? { note: message(layer.reason), left: true } : {}),
    })),
  ]
}

/** Whether a refusal is about the file chosen: another one may do. */
export function ofTheFile(problem: unknown): boolean {
  const code = (problem as Partial<Failure> | null)?.code
  return typeof code === 'string' && code.startsWith('sceneFile')
}

/** The largest file read, in bytes: `MAX_BYTES` of `src-tauri/src/scenes/files.rs`. */
const MAX_FILE_BYTES = 1024 * 1024

const refusal = (code: string): Failure => ({ code, params: {} })

/** A chosen file's text; one too large is refused before it is read. */
export async function sceneFileText(file: Pick<File, 'size' | 'arrayBuffer'>): Promise<string> {
  if (file.size > MAX_FILE_BYTES) throw refusal('sceneFileTooLarge')
  // The engine's own words for it follow its language, not Candeo's.
  const bytes = await file.arrayBuffer().catch(() => {
    throw refusal('sceneFileNotRead')
  })
  try {
    // `fatal`: replaced characters would be saved as if they were the sender's.
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes)
  } catch {
    throw refusal('sceneFileInvalid')
  }
}

/** A chosen file's text, and what it brings: *Import* sends the text reviewed. */
export interface ReviewedFile {
  text: string
  review: SceneReview
}

/**
 * Reads then reviews each file chosen; answers `null` for one chosen before the
 * last, whichever of the two steps ends late.
 */
export function fileReviews(
  review: (text: string) => Promise<SceneReview>,
): (file: Pick<File, 'size' | 'arrayBuffer'>) => Promise<ReviewedFile | null> {
  let last = 0
  return async (file) => {
    const mine = ++last
    try {
      const text = await sceneFileText(file)
      if (mine !== last) return null
      const answer = { text, review: await review(text) }
      return mine === last ? answer : null
    } catch (e) {
      if (mine === last) throw e
      return null
    }
  }
}

/** What taking a file in does in the view. */
export interface ImportView {
  review: (text: string) => Promise<SceneReview>
  add: (text: string, without: readonly number[]) => Promise<ImportedScene>
  /** Takes away the review shown, and what was said before. */
  clear: () => void
  show: (file: ReviewedFile) => void
  refuse: (problem: unknown, file: string) => void
  added: (scenes: ListedScene[], notice: string) => void
  /** Whether a device is there to preview a scene on. */
  hasTarget: () => boolean
  preview: (name: string) => void
}

/** *Import…*: the file chosen is reviewed, then its scene added by *Import*. */
export function sceneImports(view: ImportView) {
  const reviewLast = fileReviews(view.review)
  /** Whether *Import* was confirmed and not answered yet. */
  let adding = false
  return {
    async choose(file: Pick<File, 'name' | 'size' | 'arrayBuffer'>): Promise<void> {
      if (adding) return
      view.clear()
      try {
        const read = await reviewLast(file)
        if (read) view.show(read)
      } catch (e) {
        view.refuse(e, file.name)
      }
    },
    async add(text: string, without: readonly number[]): Promise<void> {
      adding = true
      try {
        const { name, scenes } = await view.add(text, without)
        view.added(scenes, t('scenes.imported', { name }))
        if (view.hasTarget()) view.preview(name)
      } finally {
        adding = false
      }
    },
  }
}

/** What is wrong with a value, and what replaces it. A text from the file is cut, and says so: it can be as long as the file. */
function repairText(repair: Repair): { wrong: string; fix: string } {
  const cut = cutName(repair.found, SAVED_NAME_MAX)
  const found = cut === repair.found ? cut : `${cut}…`
  switch (repair.field) {
    case 'opacity':
      return {
        wrong: t('scenes.repair.opacity', { found }),
        fix: t('scenes.repair.setOpacity', { set: repair.set }),
      }
    case 'floor':
      return {
        wrong: t('scenes.repair.floor', { found }),
        fix: t('scenes.repair.setFloor', { set: repair.set }),
      }
    case 'blend':
      return {
        wrong: t('scenes.repair.blend', { found }),
        fix: t('scenes.repair.setBlend', { blend: t('layers.blends.screen') }),
      }
    case 'follows':
      return { wrong: t('scenes.repair.follows', { found }), fix: t('scenes.repair.setFollows') }
  }
}

/** The layers of a file to go without, by their place, and how to change that. */
export interface LeavingOut {
  without: readonly number[]
  leave: (place: number, out: boolean) => void
}

/** What a file brings: its name, its effect, its layers, and what is wrong with each. */
export function reviewItems(
  review: SceneReview,
  effectName: (key: string) => string,
  { without, leave }: LeavingOut,
): SavedItem[] {
  const row = (label: string, { effect, reason }: SceneLayer): SavedItem => ({
    label,
    // A user's effect is this library's, which may not be the sender's (§7).
    value: effect.startsWith('user:')
      ? t('scenes.yours', { effect: effectName(effect) })
      : effectName(effect),
    ...(reason ? { note: message(reason), left: true } : {}),
  })
  return [
    {
      label: t('layers.save.name'),
      value: review.name,
      ...(review.renamed
        ? { note: t('scenes.importNamed', { name: review.name, free: review.renamed }) }
        : {}),
    },
    row(t('scenes.base'), review.base),
    ...review.layers.map((layer, i): SavedItem => {
      const item = row(t('scenes.layer', { n: i + 1 }), layer)
      if (!layer.repairs?.length) return item
      const out = without.includes(i + 1)
      const texts = layer.repairs.map(repairText)
      return {
        ...item,
        // Whether it is taken in: a missing effect, said beside, does not prevent it.
        left: out,
        choice: {
          wrong: texts.map((r) => r.wrong),
          fix: texts.map((r) => r.fix),
          leave: t('scenes.repair.leave'),
          out,
          choose: (leaveOut) => leave(i + 1, leaveOut),
        },
      }
    }),
  ]
}

/** A layer of the picked scene, in its card. */
export interface SceneRow {
  n: number
  name: string
  /** Why it is left out, or failed: what *Apply* would not show. */
  problem: string | null
  /** Some of its keys are not there. */
  note: string | null
}

/** The card's layers, the top one first as in the stack. */
export function sceneRows(
  shown: ScenePreview,
  running: ReadonlyArray<{ layer: string; error: string | null }>,
  effectName: (key: string) => string,
): SceneRow[] {
  return shown.layers
    .map((layer, i) => {
      const failed = layer.id ? running.find((r) => r.layer === layer.id)?.error : null
      return {
        n: i + 1,
        name: effectName(layer.effect),
        problem: layer.reason ? message(layer.reason) : (failed ?? layer.error ?? null),
        note:
          !layer.reason && layer.missingKeys > 0
            ? t('scenes.missingKeys', { n: layer.missingKeys }, layer.missingKeys)
            : null,
      }
    })
    .reverse()
}
