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

/** The same, and the sign that writes them by number: a text may hold it. */
const TO_WRITE = new RegExp(`${UNSEEN.source}|⟨`, 'gu')

/** A name, without its own directions and kept apart from the text around it. */
export function apartName(name: string): string {
  return `\u2068${name.replace(DIRECTIONS, '').replace(/\s+/g, ' ')}\u2069`
}

/**
 * A text to compare with another: what draws nothing is written by its number,
 * a space aside when it stands alone between two words. So is the sign that opens
 * such a number: two different texts never read the same.
 */
export function exactText(text: string): string {
  const said = text.replace(TO_WRITE, (c, at: number) => {
    const before = text[at - 1]
    const alone = before !== undefined && before !== ' ' && at < text.length - 1
    return c === ' ' && alone ? c : byNumber(c)
  })
  return `\u2068${said}\u2069`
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
  return source.replace(DIRECTIONS, byNumber)
}

function byNumber(character: string): string {
  const number = character.codePointAt(0) ?? 0
  return `⟨U+${number.toString(16).toUpperCase().padStart(4, '0')}⟩`
}
