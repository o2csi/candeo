import { describe, expect, it } from 'vitest'

import { onScreen } from './ledColor'

describe('onScreen', () => {
  it('lifts a dark colour and keeps its hue', () => {
    expect(onScreen([6, 12, 28])).toEqual([20, 40, 93])
  })

  it('draws a colour at full strength as it was picked', () => {
    expect(onScreen([255, 96, 0])).toEqual([255, 96, 0])
  })

  it('leaves an unlit key black', () => {
    expect(onScreen([0, 0, 0])).toEqual([0, 0, 0])
  })
})
