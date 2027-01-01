/**
 * The tour of the tabs (`docs/design/welcome.md` §6): one element at a time,
 * lit in its own screen, with a line that says what it is for.
 *
 * An element is named by its `data-tour` attribute. What decides is here, apart
 * from the window: which stops there are, and where the bubble goes.
 */

import { ref } from 'vue'

export type StopId =
  | 'effects'
  | 'layers'
  | 'follow'
  | 'automations'
  | 'devices'
  | 'games'
  | 'gamesOff'
  | 'activity'
  | 'help'

export interface Stop {
  id: StopId
  route: string
  /** `data-tour` names, the first one on screen wins: a fold or an empty list hides some. */
  targets: readonly string[]
}

/**
 * The stops, in order. Without the *Games* tab, what shows it is pointed at in
 * *Settings*: someone new would not learn that games exist.
 */
export function tourStops(games: boolean): Stop[] {
  const stops: Stop[] = [
    { id: 'effects', route: '/', targets: ['effects'] },
    { id: 'layers', route: '/', targets: ['layers', 'controlled'] },
    { id: 'follow', route: '/', targets: ['follow', 'detail'] },
    { id: 'automations', route: '/automations', targets: ['rule', 'newRule'] },
    { id: 'devices', route: '/devices', targets: ['release', 'control', 'devices'] },
  ]
  if (games) stops.push({ id: 'games', route: '/games', targets: ['game'] })
  stops.push({ id: 'activity', route: '/activity', targets: ['activity'] })
  if (!games) stops.push({ id: 'gamesOff', route: '/settings', targets: ['games'] })
  stops.push({ id: 'help', route: '/settings', targets: ['help'] })
  return stops
}

export interface Box {
  left: number
  top: number
  width: number
  height: number
}

/** What is left of an element inside all the boxes that cut it, `null` when nothing is. */
export function visiblePart(target: Box, cuts: readonly Box[]): Box | null {
  let { left, top } = target
  let right = left + target.width
  let bottom = top + target.height
  for (const cut of cuts) {
    left = Math.max(left, cut.left)
    top = Math.max(top, cut.top)
    right = Math.min(right, cut.left + cut.width)
    bottom = Math.min(bottom, cut.top + cut.height)
  }
  return right > left && bottom > top ? { left, top, width: right - left, height: bottom - top } : null
}

/** Between the lit element and the bubble, and between the bubble and the window's edge. */
const GAP = 12
const EDGE = 8

const within = (at: number, size: number, room: number) =>
  Math.max(EDGE, Math.min(at, room - size - EDGE))

/**
 * Where the bubble goes: beside the element, else under or over it, else over
 * its lower right corner, which an element as large as the window leaves. In the
 * middle of the window without one.
 */
export function bubblePlace(
  target: Box | null,
  bubble: { width: number; height: number },
  room: { width: number; height: number },
): { left: number; top: number } {
  if (target === null) {
    return { left: (room.width - bubble.width) / 2, top: (room.height - bubble.height) / 2 }
  }
  const right = target.left + target.width
  const bottom = target.top + target.height
  const top = within(target.top, bubble.height, room.height)
  const left = within(target.left, bubble.width, room.width)
  if (right + GAP + bubble.width + EDGE <= room.width) return { left: right + GAP, top }
  if (bottom + GAP + bubble.height + EDGE <= room.height) return { left, top: bottom + GAP }
  if (target.top - GAP - bubble.height >= EDGE) return { left, top: target.top - GAP - bubble.height }
  if (target.left - GAP - bubble.width >= EDGE) return { left: target.left - GAP - bubble.width, top }
  return {
    left: within(right - bubble.width - GAP, bubble.width, room.width),
    top: within(bottom - bubble.height - GAP, bubble.height, room.height),
  }
}

/** `null` closed, `offer` asking whether to take it, a stop's rank otherwise. */
const at = ref<number | 'offer' | null>(null)

export function useTour() {
  return {
    at,
    /** At the end of the guide: a question, never the tour itself. */
    offer(): void {
      at.value = 'offer'
    },
    start(): void {
      at.value = 0
    },
    close(): void {
      at.value = null
    },
  }
}
