/**
 * What to offer when the file is no longer the version the editor knows
 * (`docs/design/mcp-server.md` §3.2): an assistant replaced or deleted the
 * effect, or another program did.
 *
 * The text on screen is never lost: it stays until someone loads the other one.
 */

export type FileChoice =
  /** The file holds something else: load it, or replace it. */
  | { kind: 'changed'; version: string }
  /** The file is gone: create the effect again. */
  | { kind: 'gone' }

function codeOf(refusal: unknown): string | null {
  return typeof refusal === 'object' && refusal !== null && 'code' in refusal
    ? String(refusal.code)
    : null
}

/**
 * Nothing says which version a text would replace: its file was never read. Told
 * apart from no refusal at all, and asked about as a file that changed.
 */
export const UNREAD = { code: 'effectFileChanged', params: {} } as const

/**
 * The version of the file the text on screen replaces, once `disk` is read: the
 * one a restored draft was written over, which the file may no longer hold, and
 * `null` when that draft does not say.
 */
export function versionUnder(disk: string, draft: { over: string | null } | null): string | null {
  return draft === null ? disk : draft.over
}

/**
 * What a refusal leaves to choose, or `null` when it is not about the file's
 * version. `read` reads the file as it is now: it may have gone since.
 */
export async function choiceAfter(
  refusal: unknown,
  read: () => Promise<string>,
): Promise<FileChoice | null> {
  const code = codeOf(refusal)
  if (code === 'effectNotFound') return { kind: 'gone' }
  if (code !== 'effectFileChanged') return null
  try {
    return { kind: 'changed', version: await read() }
  } catch (e) {
    if (codeOf(e) === 'effectNotFound') return { kind: 'gone' }
    throw e
  }
}
