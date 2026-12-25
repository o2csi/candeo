/**
 * What the effects screen shows someone who has never controlled a device
 * (`docs/design/welcome.md`): the way to a first light, in place of three empty
 * columns.
 *
 * Nothing is stored. *Release* keeps its decision in the settings, so a device
 * once controlled never reads `detected` again: whoever already uses Candeo is
 * told apart without a "seen" flag.
 */

import { ref } from 'vue'

import type { DeviceInfo, UnsupportedDevice } from '../api/types'
import { applies, type Offers, type Wants } from './applies'
import { ids } from './devicesPage'

export type WelcomeStep =
  /** Plugged in and known: controlling it is one click. */
  | { kind: 'ready'; devices: DeviceInfo[] }
  /** Known by a definition nobody has checked on the device: tried from *Devices*. */
  | { kind: 'untried'; devices: DeviceInfo[] }
  /** Seen on the computer, described by no definition. */
  | { kind: 'unsupported'; devices: UnsupportedDevice[] }
  | { kind: 'none' }
  /** Just controlled from here: choosing its first effect. */
  | { kind: 'pick'; device: DeviceInfo }

export function welcomeStep(
  devices: readonly DeviceInfo[],
  unsupported: readonly UnsupportedDevice[],
  /** The device controlled from the welcome, as `ids` writes it. */
  picking: string | null,
  /** The person asked for the whole screen. */
  skipped: boolean,
): WelcomeStep | null {
  if (skipped) return null
  const chosen = devices.find((d) => d.state === 'adopted' && ids(d) === picking)
  // Controlled but not open, or unplugged since: not a first light any more. A
  // split device is lit region by region, which the columns are made for.
  if (chosen) return chosen.open && !chosen.split ? { kind: 'pick', device: chosen } : null
  // No device at all is a list not read yet: the built-in ones are always in it.
  if (devices.length === 0 || devices.some((d) => d.state !== 'detected')) return null

  const plugged = devices.filter((d) => d.present)
  const ready = plugged.filter((d) => d.origin !== 'unverified')
  if (ready.length > 0) return { kind: 'ready', devices: ready }
  if (plugged.length > 0) return { kind: 'untried', devices: plugged }
  if (unsupported.length > 0) return { kind: 'unsupported', devices: [...unsupported] }
  return { kind: 'none' }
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

/**
 * Kept for the session, whatever tab is opened meanwhile. A new launch starts
 * over: by then a device is controlled, or there is still something to welcome.
 */
const picking = ref<string | null>(null)
const skipped = ref(false)

export function useWelcome() {
  return {
    picking,
    skipped,
    /** The way out to the whole screen, asked for or reached. */
    leave(): void {
      picking.value = null
      skipped.value = true
    },
    /** Every device was forgotten: there is a first light to make again. */
    restart(): void {
      picking.value = null
      skipped.value = false
    },
  }
}
