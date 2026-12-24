// Gauge — a value as a bar across the keys it is given.
//
// Made to be a layer: the processor's load along the function keys, over the
// lighting already there. The value is an ordinary setting, so it follows a
// signal, the sound or the computer like any other. The engine puts the setting
// back when a signal expires or the computer has no such reading; a sound that
// stops goes down to 0, an empty bar. Nothing is remembered here.
//
// Keys are counted, not measured: in the order of their centres along the bar,
// half the value lights half of them, whatever the gaps between groups of keys
// and however wide a key is. Keys side by side across the bar, a row when it
// rises, light together. The last one reached is lit by how far the bar goes
// into it, so the bar grows smoothly.
//
// Past its end the bar is black: what is under a layer shows through with
// screen, the default blend, and with cover as little as its opacity says.

import { center, defineEffect, mix } from '@candeo/effects-api'

const LOW = { r: 40, g: 220, b: 90 }
const HIGH = { r: 255, g: 40, b: 60 }
const BLACK = { r: 0, g: 0, b: 0 }

export default defineEffect({
  description: {
    en: 'A bar as long as the value it follows: the processor’s load, the sound or a signal',
    fr: 'Une barre aussi longue que la valeur suivie : la charge du processeur, le son ou un signal',
  },
  kinds: 'all',
  requires: ['geometry'],
  params: {
    value: {
      kind: 'number',
      label: { en: 'Level (%)', fr: 'Niveau (%)' },
      min: 0,
      max: 100,
      default: 50,
    },
    low: { kind: 'color', label: { en: 'Low level', fr: 'Niveau bas' }, default: LOW },
    high: { kind: 'color', label: { en: 'High level', fr: 'Niveau haut' }, default: HIGH },
    direction: {
      kind: 'choice',
      label: { en: 'Direction', fr: 'Sens' },
      options: [
        { value: 'right', label: { en: 'Left to right', fr: 'De gauche à droite' } },
        { value: 'left', label: { en: 'Right to left', fr: 'De droite à gauche' } },
        { value: 'up', label: { en: 'Bottom to top', fr: 'De bas en haut' } },
        { value: 'down', label: { en: 'Top to bottom', fr: 'De haut en bas' } },
      ],
      default: 'right',
    },
  },
  render({ layout, frame, params }) {
    const low = params.low ?? LOW
    const high = params.high ?? HIGH
    const direction = params.direction ?? 'right'
    const level = (params.value ?? 50) / 100

    const vertical = direction === 'up' || direction === 'down'
    const sign = direction === 'left' || direction === 'up' ? -1 : 1
    // To a hundredth of a key: a drawing's rounding must not split a row.
    const placed = layout.keys
      .map((key) => {
        const { x, y } = center(key)
        return { key, at: sign * Math.round((vertical ? y : x) * 100) }
      })
      .sort((a, b) => a.at - b.at)

    const count = placed.length
    let first = 0
    while (first < count) {
      let next = first + 1
      while (next < count && placed[next].at === placed[first].at) next++
      const size = next - first
      const filled = Math.min(1, Math.max(0, (level * count - first) / size))
      // From the first keys to the last ones; keys that are the whole bar, a
      // single light for one, take the colour of the value itself.
      const along = size < count ? first / (count - size) : level
      const colour = mix(BLACK, mix(low, high, along), filled)
      for (const { key } of placed.slice(first, next)) frame.set(key, colour)
      first = next
    }
  },
})
