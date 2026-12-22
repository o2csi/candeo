/**
 * The effect the Effects screen selects for a device (#118): the one running on
 * it, else the one it remembers, as long as the library still holds it.
 *
 * `library` is every effect installed, not only those the gallery offers: the
 * gallery follows the layout on screen, which is still the previous device's
 * for the length of a round trip. Coming from a device of three zones, a
 * keyboard's *Equalizer* would be judged on the zones and lost. A firmware
 * effect is its device's own and is never in the library.
 *
 * `null` leaves the choice to the screen's fallback, the first effect.
 */
export function deviceEffect(
  running: string | null,
  remembered: string | null,
  library: readonly string[],
): string | null {
  const known = (id: string) => id.startsWith('hardware:') || library.includes(id)
  return [running, remembered].find((id) => id !== null && known(id)) ?? null
}
