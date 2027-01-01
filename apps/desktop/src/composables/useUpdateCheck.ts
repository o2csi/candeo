/**
 * What Candeo knows of newer versions (#139, #541), shared by the whole window.
 *
 * Asking is the application's (`src-tauri/src/update.rs`), which does it with no
 * window too. This reads what it found, and again when it says it changed.
 */

import { computed, ref } from 'vue'

import { checkForUpdate, getUpdateCheck, onUpdateChanged, type UpdateCheck } from '../api/candeo'
import { message, warn } from '../api/journal'

const status = ref<UpdateCheck | null>(null)

/** The version to update to, while there is one. */
const newer = computed(() => status.value?.offer ?? null)

let reading = 0
let following = false

/** Reads the state; an answer overtaken by a later one is dropped. */
async function read(): Promise<void> {
  const mine = ++reading
  const answer = await getUpdateCheck()
  if (mine === reading) {
    status.value = answer
  }
}

export function useUpdateCheck() {
  /** Reads what is known, and follows it from then on, once per window. */
  async function start(): Promise<void> {
    if (!following) {
      following = true
      await onUpdateChanged(() => {
        read().catch((e: unknown) => warn('updates', `not read: ${message(e, 'en')}`, e))
      })
    }
    await read()
  }

  return { status, newer, start, checkNow: checkForUpdate }
}

/** Test seam: the shared state outlives a component, so tests reset it. */
export function forgetUpdateCheck(): void {
  status.value = null
  following = false
}
