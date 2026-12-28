/**
 * What the *Effects* view shows of scenes (`docs/design/scenes.md`), as
 * functions tested without the view.
 */

import { message } from '../api/journal'
import type { ListedScene, SceneLayer, ScenePreview, SceneUndo } from '../api/scenes'
import { targetFor, targetKey, type Target } from '../api/target'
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

/** *Your scenes* shows for the base alone: a layer's row takes a layer. */
export function showsScenes(selection: Selection, target: Target | null, items: number): boolean {
  return selection.kind === 'base' && target !== null && items > 0
}

/** *Save the scene…* saves what is applied: absent while the card shows anything else. */
export function canSaveScene(shown: {
  selection: Selection
  picked: string | null
  hardware: boolean
  applied: boolean
}): boolean {
  return shown.selection.kind === 'base' && shown.picked === null && !shown.hardware && shown.applied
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
