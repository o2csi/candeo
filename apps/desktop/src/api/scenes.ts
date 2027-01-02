/**
 * Scenes: an effect with its settings and its layers, under a name, put back on
 * any device or region (`docs/design/scenes.md`). Mirror of
 * `src-tauri/src/scenes.rs`.
 *
 * `useSettings` calls the commands that read or replace the lighting kept for a
 * target: the settings moved just before must be written first.
 */

import { invoke } from '@tauri-apps/api/core'

import type { Bindings, EffectParams } from './candeo'
import { deviceOf, regionOf, type Target } from './target'
import type { DeviceRef, Failure } from './types'

/** A scene in the list. */
export interface ListedScene {
  name: string
  effect: string
  /** How many layers it holds. */
  layers: number
}

/** A layer, and why it is left out when it is. */
export interface SceneLayer {
  effect: string
  reason?: Failure
}

/** A layer left out of what was saved or exported. */
export interface LeftOut {
  /** From the bottom of the device's stack, the first being 1. */
  place: number
  effect: string
  reason: Failure
}

/** What a scene saved now from a target would hold; layers bottom to top. */
export interface SceneContent {
  effect: string
  layers: SceneLayer[]
}

/** The scenes once one was saved, and the layers it was saved without. */
export interface SavedScene {
  scenes: ListedScene[]
  leftOut: LeftOut[]
}

/** A target's lighting written in a file, and the layers it goes without. */
export interface ExportedLighting {
  /** Its effect's name. */
  name: string
  file: string
  leftOut: LeftOut[]
}

export interface SceneDeletion {
  /** What puts it back. */
  deletion: number
  scenes: ListedScene[]
}

/** A scene as it is on a target. */
export interface ScenePreview {
  name: string
  effect: string
  /** Why its base cannot run there: *Apply* would be refused. */
  refused?: Failure
  values: EffectParams
  bindings: Bindings
  /** Bottom to top; `id` names the ones previewed in the preview's status, `error` why one did not load. */
  layers: Array<SceneLayer & { id?: string; error?: string; missingKeys: number }>
}

/** The last scene applied, while it can be undone. */
export interface SceneUndo {
  application: number
  name: string
  device: DeviceRef
  region?: string
}

/** A value no layer can run with, and what *Import* puts in its place. */
export type Repair =
  | { field: 'opacity' | 'floor'; found: string; set: number }
  /** An unknown blend becomes *Screen*; an unknown source is no longer followed. */
  | { field: 'blend' | 'follows'; found: string }

/** A layer a file brings, and what is corrected in it. */
export type BroughtLayer = SceneLayer & { repairs?: Repair[] }

/** What a file brings, read by Rust and not saved; layers bottom to top. */
export interface SceneReview {
  name: string
  /** The name it would take now, its own being taken. */
  renamed?: string
  base: SceneLayer
  layers: BroughtLayer[]
}

/** The scenes once a file's was added, and the name it took. */
export interface ImportedScene {
  name: string
  scenes: ListedScene[]
}

const at = (target: Target) => ({ device: deviceOf(target), region: regionOf(target) })

/** The scenes that can be offered, in the order they were saved. */
export function listScenes(): Promise<ListedScene[]> {
  return invoke('list_scenes')
}

/** Read before saving or updating: nothing is written. */
export function sceneContent(target: Target): Promise<SceneContent> {
  return invoke('scene_content', at(target))
}

export function saveScene(name: string, target: Target): Promise<SavedScene> {
  return invoke('save_scene', { name, ...at(target) })
}

/** Replaces what a scene holds; its name and its place stay. */
export function updateScene(name: string, target: Target): Promise<SavedScene> {
  return invoke('update_scene', { name, ...at(target) })
}

export function renameScene(from: string, to: string): Promise<ListedScene[]> {
  return invoke('rename_scene', { from, to })
}

export function deleteScene(name: string): Promise<SceneDeletion> {
  return invoke('delete_scene', { name })
}

/** Refused once the scenes changed since the deletion. */
export function restoreScene(deletion: number): Promise<ListedScene[]> {
  return invoke('restore_scene', { deletion })
}

/** Writes a scene in a new file of the Downloads folder; answers the file's name. */
export function exportScene(name: string): Promise<string> {
  return invoke('export_scene', { name })
}

/** Writes the lighting kept for a target in a new file of the Downloads folder; the gallery keeps nothing of it. */
export function exportLighting(target: Target): Promise<ExportedLighting> {
  return invoke('export_lighting', at(target))
}

/** Says what the text of a file brings: nothing is written. */
export function reviewSceneFile(text: string): Promise<SceneReview> {
  return invoke('review_scene_file', { text })
}

/**
 * Adds the scene of a file, last, under the first free name: corrected, and
 * without the layers at these places, from the bottom, the first being 1.
 */
export function importScene(text: string, without: readonly number[]): Promise<ImportedScene> {
  return invoke('import_scene', { text, without })
}

/** Previews a scene on a target, and says what it is there. */
export function startPreviewScene(name: string, target: Target): Promise<ScenePreview> {
  return invoke('start_preview_scene', { name, ...at(target) })
}

/** Puts a scene on a target, in place of its effect and all its layers. */
export function applyScene(name: string, target: Target): Promise<SceneUndo> {
  return invoke('apply_scene', { name, ...at(target) })
}

/** The *Undo* to offer, `null` once the lighting changed. */
export function sceneUndo(): Promise<SceneUndo | null> {
  return invoke('scene_undo')
}

export function undoScene(application: number): Promise<void> {
  return invoke('undo_scene', { application })
}
