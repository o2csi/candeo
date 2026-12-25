/**
 * The guide that stands in for the effects screen (`docs/design/welcome.md`):
 * a first light and a first layer, for someone who has never controlled a
 * device, or asked again from *Settings*.
 *
 * Nothing is stored. *Release* keeps its decision in the settings, so a device
 * once controlled never reads `detected` again: whoever already uses Candeo is
 * told apart without a "seen" flag.
 */

import { ref } from 'vue'

import type { NewLayer } from '../api/layers'
import type { DeviceInfo, UnsupportedDevice } from '../api/types'
import { applies, type Offers, type Wants } from './applies'
import { ids } from './devicesPage'

/** The guide's four steps, in order. */
export type Phase = 'hello' | 'light' | 'effect' | 'layer'

/** Where someone stands in the guide. Kept for the session, nothing is stored. */
export interface Progress {
  phase: Phase
  /** The device controlled from the guide, as `ids` writes it. */
  picking: string | null
  /** Back at the list of devices, with one controlled from here already. */
  choosing: boolean
  /** The person asked for the whole screen. */
  skipped: boolean
  /** Asked for from *Settings*. */
  again: boolean
  /** The effect last chosen on the drawing. */
  effect: string | null
  /** The layer is over the effect on the drawing. */
  drawnLayer: boolean
  /** The id of the layer added on each device: one like it may be someone's own. */
  layers: Readonly<Record<string, string>>
}

const START: Progress = {
  phase: 'hello',
  picking: null,
  choosing: false,
  skipped: false,
  again: false,
  effect: null,
  drawnLayer: false,
  layers: {},
}

export type WelcomeStep =
  | { kind: 'hello' }
  /** Plugged in and known: controlling it is one click. */
  | { kind: 'ready'; devices: DeviceInfo[] }
  /** Known by a definition nobody has checked on the device: tried from *Devices*. */
  | { kind: 'untried'; devices: DeviceInfo[] }
  /** Seen on the computer, described by no definition. */
  | { kind: 'unsupported'; devices: UnsupportedDevice[] }
  | { kind: 'none' }
  /**
   * Choosing an effect, then adding a layer: on the device just controlled from
   * here, or, with `null`, on the drawing alone.
   */
  | { kind: 'effect' | 'layer'; device: DeviceInfo | null }

/** Whoever once controlled a device: *Release* keeps its decision too. */
function everControlled(devices: readonly DeviceInfo[]): boolean {
  return devices.some((d) => d.state !== 'detected')
}

export function welcomeStep(
  devices: readonly DeviceInfo[],
  unsupported: readonly UnsupportedDevice[],
  { phase, picking, choosing, skipped, again }: Omit<Progress, 'effect' | 'drawnLayer' | 'layers'>,
): WelcomeStep | null {
  // No device at all is a list not read yet: the built-in ones are always in it.
  if (skipped || devices.length === 0) return null
  const chosen = devices.find((d) => d.state === 'adopted' && ids(d) === picking)
  // Controlled but not open, or unplugged since: not a first light any more. A
  // split device is lit region by region, which the columns are made for.
  if (chosen) {
    if (!chosen.open || chosen.split) return null
    return { kind: phase === 'layer' ? 'layer' : 'effect', device: chosen }
  }
  const known = everControlled(devices)
  if (known && !again && !choosing) return null

  if (phase === 'hello') return { kind: 'hello' }
  // Someone who has their lighting sees the guide on the drawing: it would
  // replace the effect and the layers they chose.
  if (phase !== 'light' || (known && !choosing)) return { kind: phase === 'layer' ? 'layer' : 'effect', device: null }

  const plugged = devices.filter((d) => d.present)
  const ready = plugged.filter((d) => d.origin !== 'unverified')
  if (ready.length > 0) return { kind: 'ready', devices: ready }
  if (plugged.length > 0) return { kind: 'untried', devices: plugged }
  if (unsupported.length > 0) return { kind: 'unsupported', devices: [...unsupported] }
  return { kind: 'none' }
}

/**
 * The steps this person goes through, in order. Someone who already controls a
 * device has none to light; without the effect it adds, there is no layer step.
 */
export function phasesFor(
  devices: readonly DeviceInfo[],
  { picking, choosing }: Pick<Progress, 'picking' | 'choosing'>,
  layer: boolean,
): Phase[] {
  const phases: Phase[] = ['hello']
  if (picking !== null || choosing || !everControlled(devices)) phases.push('light')
  phases.push('effect')
  if (layer) phases.push('layer')
  return phases
}

/** The step of the guide a screen of it belongs to. */
export function phaseOf(step: WelcomeStep): Phase {
  return step.kind === 'hello' || step.kind === 'effect' || step.kind === 'layer' ? step.kind : 'light'
}

/** Offered first, in this order: the shipped effects' file names. */
const FIRST = ['Diagonal wave', 'Breathing', 'Ripples', 'Starry night']

/** What the choice of the first effects reads of one. */
export interface Offered extends Wants {
  name: string
  nature: string
  state: string
  game: string | null
  readsClock: boolean
  readsSignals: boolean
  readsAudio: boolean
  readsSystem: boolean
}

/**
 * Four effects to start with, among those the device can show. One lit by zones
 * has neither rows nor keys: what is missing from the list is made up with
 * built-in effects that light it alone, without sound, signals or key presses.
 */
export function firstEffects<E extends Offered>(library: readonly E[], device: Offers): E[] {
  const ready = library.filter(
    (e) => e.nature === 'builtin' && e.state === 'ready' && e.game === null && applies(e, device),
  )
  const first = FIRST.flatMap((name) => ready.filter((e) => e.name === name))
  const others = ready.filter(
    (e) =>
      !FIRST.includes(e.name) &&
      !(e.readsKeys || e.readsClock || e.readsSignals || e.readsAudio || e.readsSystem),
  )
  return [...first, ...others].slice(0, FIRST.length)
}

/** What the drawing alone offers its effects: a keyboard. */
export const DRAWN_KEYBOARD: Offers = { lights: 'keys', capabilities: ['matrix', 'geometry'] }

/** The effect the guide's layer draws: a shipped effect's file name. */
export const LAYER_EFFECT = 'Breathing'

/**
 * The layer the guide adds: a red pulse on the movement keys, which no first
 * effect can be taken for. It covers what is under it, so that it stays red.
 */
export function guideLayer(effect: string): NewLayer {
  return {
    effect,
    values: { color: { r: 255, g: 0, b: 0 }, period: 2 },
    mask: { group: 'wasd' },
    blend: 'cover',
  }
}

/**
 * The effect the drawing shows: the one chosen, even on a device lit by zones
 * whose list is not the drawing's, else the first of the list.
 */
export function drawnEffect<E extends Offered & { id: string }>(
  library: readonly E[],
  chosen: string | null,
): string | null {
  const kept = library.find((e) => e.id === chosen && e.state === 'ready' && applies(e, DRAWN_KEYBOARD))
  return (kept ?? firstEffects(library, DRAWN_KEYBOARD)[0])?.id ?? null
}

/**
 * Kept for the session, whatever tab is opened meanwhile. A new launch starts
 * over: by then a device is controlled, or there is still something to welcome.
 */
const progress = ref<Progress>({ ...START })

export function useWelcome() {
  return {
    progress,
    go(phase: Phase): void {
      progress.value = { ...progress.value, phase, choosing: false }
    },
    /** *Control* was pressed on this device: its first effect comes next, once it is open. */
    pick(device: string): void {
      progress.value = { ...progress.value, picking: device }
    },
    /** Back to the devices, to light another one: the first stays as it is. */
    chooseDevice(): void {
      progress.value = { ...progress.value, phase: 'light', picking: null, choosing: true }
    },
    choose(effect: string): void {
      progress.value = { ...progress.value, effect }
    },
    drawLayer(drawnLayer: boolean): void {
      progress.value = { ...progress.value, drawnLayer }
    },
    /** The layer added on this device, `null` once taken out. */
    keepLayer(device: string, layer: string | null): void {
      const { [device]: _, ...others } = progress.value.layers
      progress.value = { ...progress.value, layers: layer === null ? others : { ...others, [device]: layer } }
    },
    /** The way out to the whole screen, asked for or reached. */
    leave(): void {
      progress.value = { ...START, skipped: true }
    },
    /** Every device was forgotten: there is a first light to make again. */
    restart(): void {
      progress.value = { ...START }
    },
    /** *See the guide again*, in *Settings*. */
    replay(): void {
      progress.value = { ...START, again: true }
    },
  }
}
