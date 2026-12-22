/** The keyboards rules draw on: each one's layout and key groups, read once. */

import { ref } from 'vue'

import { getLayout } from '../api/candeo'
import { maskChoices } from '../api/layers'
import type { DeviceRef } from '../api/types'
import type { Board } from './place'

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
