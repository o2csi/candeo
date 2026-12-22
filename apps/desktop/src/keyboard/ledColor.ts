/**
 * The colour a screen shows for what a light is sent.
 *
 * A light's power follows the byte it receives, a screen's does not: sRGB gives
 * 28 out of 255 about 1 % of full light, where a light gives 11 %. Drawn as it
 * is sent, a dark background plainly lit on the keyboard is black on screen.
 *
 * The curve goes to the key's strongest channel and the others follow in
 * proportion, so that the hue stays and a colour at full strength is drawn as it
 * was picked.
 *
 * `2.2` is the screen's side, the usual approximation of sRGB. The device's side
 * is taken as linear: no keyboard's response has been measured.
 */

import type { Rgb } from '../api/types'

const SCREEN_GAMMA = 2.2

export function onScreen([r, g, b]: Rgb): Rgb {
  const strongest = Math.min(255, Math.max(r, g, b))
  if (strongest <= 0) return [0, 0, 0]
  const scale = (255 * (strongest / 255) ** (1 / SCREEN_GAMMA)) / strongest
  return [Math.round(r * scale), Math.round(g * scale), Math.round(b * scale)]
}
