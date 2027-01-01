/** The keyboards rules draw on: each one's layout and key groups, read once. */

import { ref, watch, type Ref } from 'vue'

import { getLayout, type RuleMask } from '../api/candeo'
import { maskChoices, resolveMask } from '../api/layers'
import type { DeviceRef } from '../api/types'
import type { Board } from './place'

export type { Board } from './place'

const same = (a: DeviceRef, b: DeviceRef) => a.vid === b.vid && a.pid === b.pid

export function useBoards() {
  const known = ref<Board[]>([])

  /**
   * Reads those of `devices` not known yet, controlled or not: a layout comes
   * from the device's definition. One that cannot be read is asked for again
   * the next time.
   */
  async function readBoards(devices: readonly DeviceRef[]): Promise<void> {
    const wanted = devices.filter(
      (d, i) => devices.findIndex((e) => same(d, e)) === i && !known.value.some((b) => same(b, d)),
    )
    const read = await Promise.all(
      wanted.map(async ({ vid, pid }): Promise<Board[]> => {
        try {
          const device = { vid, pid }
          const [layout, choices] = await Promise.all([getLayout(device), maskChoices(device)])
          return [{ vid, pid, name: layout.name, layout, groups: choices.groups }]
        } catch {
          return []
        }
      }),
    )
    const found = read.flat().filter((b) => !known.value.some((k) => same(k, b)))
    known.value = [...known.value, ...found]
  }

  /** The boards of these devices, in their order; a blank for one not known. */
  function boardsOf(devices: readonly DeviceRef[]): Board[] {
    return devices.map(
      ({ vid, pid }) =>
        known.value.find((b) => b.vid === vid && b.pid === pid) ?? {
          vid,
          pid,
          name: '',
          layout: null,
          groups: null,
        },
    )
  }

  return { readBoards, boardsOf }
}

/**
 * What masks set by hand light, each on its keyboard, `null` until Rust
 * answered; an entry with nothing to ask is `null` too. No mask is every light.
 * Asked again only when a mask or a keyboard changes, not each time a view reads
 * the engine's status.
 */
export function useHandMask(
  asked: () => ReadonlyArray<{ mask: RuleMask | null | undefined; board: Board } | null>,
): Ref<ReadonlyArray<readonly number[] | null>> {
  const lit = ref<ReadonlyArray<readonly number[] | null>>([])
  let latest = 0
  watch(
    () => JSON.stringify(asked().map((a) => a && [a.board.vid, a.board.pid, a.board.layout !== null, a.mask])),
    async () => {
      const now = asked()
      const mine = ++latest
      // What was lit belongs to other masks or keyboards.
      lit.value = []
      const answers = await Promise.all(
        now.map((a) => {
          if (!a) return null
          if (!a.mask) return a.board.layout?.keys.map((k) => k.index) ?? null
          return resolveMask({ vid: a.board.vid, pid: a.board.pid }, a.mask).catch(() => null)
        }),
      )
      if (mine === latest) lit.value = answers
    },
    { immediate: true },
  )
  return lit
}
