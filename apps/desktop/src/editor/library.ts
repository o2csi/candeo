/**
 * The library as the window sees it, with stale files compiled first.
 *
 * Rust lists the effects folder and compiles it, but compiles only what it is
 * asked to: listing runs nothing. So every read of the library goes through
 * here: whatever Rust reports as `stale` is compiled and recorded before the
 * list is returned (`docs/design/effects-library.md` §3).
 *
 * It runs at startup, from `App.vue`, so that effects dropped in the folder are
 * ready for the tray even if nobody opens the gallery, and on Refresh.
 */

import { compileEffect, listEffects, type EffectEntry } from '../api/candeo'
import { warn, message } from '../api/journal'

let running: Promise<EffectEntry[]> | null = null

/**
 * The library, once its stale files are compiled.
 *
 * Calls made while a pass runs share it: startup and the gallery opening at
 * the same moment must not compile every file twice.
 */
export function refreshLibrary(): Promise<EffectEntry[]> {
  running ??= compileStale().finally(() => {
    running = null
  })
  return running
}

/**
 * The library as it stands now, compiling nothing: after an effect was added,
 * already compiled. Compiling here could start an applied effect that waits for
 * it, which adding another one must not do.
 *
 * A pass under way may have listed the folder before: it ends first, so that
 * what it returns does not replace this.
 */
export async function relistLibrary(): Promise<EffectEntry[]> {
  await running?.catch(() => null)
  return listEffects()
}

async function compileStale(): Promise<EffectEntry[]> {
  const entries = await listEffects()
  const compiled = new Map<string, EffectEntry>()

  for (const entry of entries) {
    if (entry.state !== 'stale' || entry.hash === undefined) continue
    try {
      compiled.set(entry.id, await compileEffect(entry.id, entry.hash))
    } catch (e) {
      // The file changed or disappeared between the listing and now: it stays
      // stale, and the next Refresh sees its new content. One file must not
      // keep the others from compiling.
      warn('library', `${entry.id}: not compiled: ${message(e, 'en')}`, e)
    }
  }

  return entries.map((entry) => compiled.get(entry.id) ?? entry)
}
