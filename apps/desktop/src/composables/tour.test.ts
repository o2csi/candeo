import { describe, expect, it } from 'vitest'

import { bubblePlace, tourStops, useTour } from './tour'

describe('the stops of the tour', () => {
  it('go through every tab', () => {
    expect(tourStops(true).map((s) => [s.id, s.route])).toEqual([
      ['effects', '/'],
      ['layers', '/'],
      ['follow', '/'],
      ['automations', '/automations'],
      ['devices', '/devices'],
      ['games', '/games'],
      ['activity', '/activity'],
      ['help', '/settings'],
    ])
  })

  it('never open the Games tab while it is hidden, and say where to show it', () => {
    const stops = tourStops(false)
    expect(stops.map((s) => s.route)).not.toContain('/games')
    expect(stops.map((s) => s.id)).toEqual([
      'effects',
      'layers',
      'follow',
      'automations',
      'devices',
      'activity',
      'gamesOff',
      'help',
    ])
  })
})

describe('where the bubble goes', () => {
  const room = { width: 1000, height: 700 }
  const bubble = { width: 300, height: 150 }

  it('in the middle without an element to point at', () => {
    expect(bubblePlace(null, bubble, room)).toEqual({ left: 350, top: 275 })
  })

  it('beside the element', () => {
    expect(bubblePlace({ left: 100, top: 200, width: 200, height: 50 }, bubble, room)).toEqual({
      left: 312,
      top: 200,
    })
  })

  it('under one that leaves no room beside it, then over one at the bottom', () => {
    expect(bubblePlace({ left: 20, top: 100, width: 900, height: 80 }, bubble, room)).toEqual({
      left: 20,
      top: 192,
    })
    expect(bubblePlace({ left: 20, top: 600, width: 900, height: 80 }, bubble, room)).toEqual({
      left: 20,
      top: 438,
    })
  })

  it('on the left of a tall one against the right edge', () => {
    expect(bubblePlace({ left: 600, top: 10, width: 390, height: 680 }, bubble, room)).toEqual({
      left: 288,
      top: 10,
    })
  })

  it('stays in the window beside a tall element, and over one that fills it', () => {
    expect(bubblePlace({ left: 0, top: 600, width: 200, height: 400 }, bubble, room)).toEqual({
      left: 212,
      top: 542,
    })
    expect(bubblePlace({ left: 0, top: 0, width: 1000, height: 700 }, bubble, room)).toEqual({
      left: 688,
      top: 538,
    })
  })
})

describe('the tour', () => {
  it('is asked for at the end of the guide, never started by it', () => {
    const { at, offer, start, close } = useTour()
    offer()
    expect(at.value).toBe('offer')
    start()
    expect(at.value).toBe(0)
    close()
    expect(at.value).toBeNull()
  })
})
