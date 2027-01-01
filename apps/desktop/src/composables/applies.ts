/**
 * Whether an effect is offered for a device (`docs/design/device-sdk.md` §2–§3):
 * its kind of lights one the effect makes sense on, what it needs there, and
 * keys to press when it reads presses. The same rule as `Manifest::applies_to`
 * in Rust, which the tray reads.
 */

import type { DeviceRef } from '../api/types'

/** What an effect says of where it goes. */
export interface Wants {
  /** `keys`, `zones`, or `all`. */
  kinds: readonly string[]
  /** `matrix`, `geometry`. */
  requires: readonly string[]
  readsKeys: boolean
}

/** What a device offers it. */
export interface Offers {
  lights: 'keys' | 'zones'
  capabilities: readonly string[]
}

export function applies(effect: Wants, device: Offers): boolean {
  const makesSense = effect.kinds.some((kind) => kind === 'all' || kind === device.lights)
  const hasAll = effect.requires.every((capability) => device.capabilities.includes(capability))
  return makesSense && hasAll && (!effect.readsKeys || device.lights === 'keys')
}

/** What a library effect's manifest says, what it leaves out read as Rust reads it. */
export function wants(manifest: {
  kinds?: readonly string[]
  requires?: readonly string[]
  readsKeys?: boolean
}): Wants {
  return {
    kinds: manifest.kinds ?? ['keys'],
    requires: manifest.requires ?? [],
    readsKeys: manifest.readsKeys ?? false,
  }
}

/**
 * The effects a picker offers for some devices: those that apply to each, and
 * the one already chosen, which the picker must still show. With no device
 * known, every one: nothing says what would not apply.
 */
export function offeredFor<E extends Parameters<typeof wants>[0] & { id: string }>(
  effects: readonly E[],
  devices: readonly Offers[],
  chosen?: string,
): E[] {
  return effects.filter((e) => e.id === chosen || devices.every((d) => applies(wants(e), d)))
}

const sameDevice = (a: DeviceRef, b: DeviceRef) => a.vid === b.vid && a.pid === b.pid

/**
 * The devices a picker lists: those `offered`, then those chosen and offered no
 * more, a device released since or one the effect does not suit, so that they
 * can be taken away. `known` names them; one it does not know shows its numbers,
 * and one without them, from a file edited by hand, is left out.
 */
export function listedDevices(
  offered: readonly (DeviceRef & { name: string })[],
  chosen: readonly DeviceRef[],
  known: readonly (DeviceRef & { name: string })[],
): (DeviceRef & { name: string })[] {
  const hex = (n: number) => n.toString(16).padStart(4, '0')
  const readable = chosen.filter((c) => typeof c?.vid === 'number' && typeof c.pid === 'number')
  const lost = readable.filter(
    (c, i) => !offered.some((o) => sameDevice(o, c)) && readable.findIndex((d) => sameDevice(d, c)) === i,
  )
  return [
    ...offered.map(({ vid, pid, name }) => ({ vid, pid, name })),
    ...lost.map(({ vid, pid }) => ({
      vid,
      pid,
      name: known.find((k) => sameDevice(k, { vid, pid }))?.name || `${hex(vid)}:${hex(pid)}`,
    })),
  ]
}

/**
 * The devices chosen once `device` is ticked, or unticked. `null` when none
 * would be left, or none of those `offered` where one was: a rule sent only to
 * a device released since does nothing, which is what switching it off says.
 */
export function withDeviceToggled(
  chosen: readonly DeviceRef[],
  offered: readonly DeviceRef[],
  { vid, pid }: DeviceRef,
): DeviceRef[] | null {
  const left = chosen.filter((c) => !sameDevice(c, { vid, pid }))
  if (left.length === chosen.length) return [...chosen, { vid, pid }]
  const usable = (list: readonly DeviceRef[]) => list.some((c) => offered.some((o) => sameDevice(o, c)))
  return left.length && (usable(left) || !usable(chosen)) ? left : null
}

/**
 * The devices an effect goes to: of those wanted, where it applies; none left,
 * every candidate where it does. An effect nobody knows goes where it was sent.
 */
export function devicesFor<D extends Offers>(
  effect: Wants | null,
  wanted: readonly D[],
  candidates: readonly D[],
): D[] {
  if (!effect) return [...wanted]
  const kept = wanted.filter((d) => applies(effect, d))
  return kept.length ? kept : candidates.filter((d) => applies(effect, d))
}
