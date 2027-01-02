/**
 * The whole configuration as one file (`docs/design/configuration-file.md`).
 * Mirror of `src-tauri/src/configuration.rs`.
 */

import { invoke } from '@tauri-apps/api/core'

/** An item the file goes without. */
export interface LeftOut {
  kind:
    | 'effect'
    | 'builtin'
    | 'scene'
    | 'preset'
    | 'savedLayer'
    | 'savedMask'
    | 'rule'
    | 'layer'
    | 'settings'
    | 'device'
    | 'language'
    | 'theme'
  /** Empty for one that has none. */
  name: string
  /** The device it is on, for what belongs to one. */
  device?: string
}

export interface ExportedConfiguration {
  file: string
  leftOut: LeftOut[]
}

/**
 * Writes the configuration in a new file of the Downloads folder.
 *
 * Through `useSettings`, which first writes what was moved just before.
 */
export function exportConfiguration(): Promise<ExportedConfiguration> {
  return invoke('export_configuration')
}
