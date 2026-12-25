/**
 * Names other programs and people chose, shown inside a sentence of Candeo's.
 *
 * A name can hold characters that change the direction of what follows: put as
 * it is in a sentence, it would reorder the words around it, and a request could
 * read as another one (`docs/design/mcp-server.md` §4.5).
 */

/** Characters that set or isolate a direction, and are seen nowhere. */
const DIRECTIONS = /[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g

/** What draws nothing: spaces, controls, joiners, fillers and the blank braille cell. */
const UNSEEN = /[\p{Default_Ignorable_Code_Point}\p{Z}\p{C}\u2800]/gu

/** A name, without its own directions and kept apart from the text around it. */
export function apartName(name: string): string {
  return `\u2068${name.replace(DIRECTIONS, '').replace(/\s+/g, ' ')}\u2069`
}

/** Whether a name shows something. */
export function showsSomething(name: string): boolean {
  return name.replace(UNSEEN, '') !== ''
}

/**
 * Code to read before agreeing to it: a character that would reorder the line it
 * is on is written by its number instead.
 */
export function codeToRead(source: string): string {
  return source.replace(
    DIRECTIONS,
    (c) => `⟨U+${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, '0')}⟩`,
  )
}
