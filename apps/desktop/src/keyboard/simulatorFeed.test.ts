import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'

import type { DeviceRef } from '../api/types'
import { stubWindow } from '../test/window'
import { withSetup } from '../test/withSetup'

const api = vi.hoisted(() => ({
  startPreview: vi.fn(),
  stopPreview: vi.fn(),
  subscribeFrames: vi.fn(),
  subscribePreviewFrames: vi.fn(),
}))
vi.mock('../api/candeo', () => api)

const layersApi = vi.hoisted(() => ({ startPreviewStack: vi.fn() }))
vi.mock('../api/layers', () => layersApi)

import { useSimulatorFeed, type PreviewedStack } from './simulatorFeed'

const keyboard = { vid: 1, pid: 2 }

function feed() {
  const device = ref<DeviceRef | null>(keyboard)
  const showsDevice = ref(false)
  const previewed = ref<string | null>(null)
  const onError = vi.fn()
  const mounted = withSetup(() =>
    useSimulatorFeed({
      layout: () => null,
      device: () => device.value,
      showsDevice: () => showsDevice.value,
      previewed: () => previewed.value,
      params: () => ({ speed: 1 }),
      bindings: () => ({ colour: 'signal:status' }),
      onError,
    }),
  )
  return { device, showsDevice, previewed, onError, ...mounted }
}

beforeEach(() => {
  vi.useFakeTimers()
  stubWindow()
  vi.resetAllMocks()
  api.startPreview.mockResolvedValue(undefined)
  layersApi.startPreviewStack.mockResolvedValue(undefined)
  api.stopPreview.mockResolvedValue(undefined)
  api.subscribeFrames.mockResolvedValue(() => {})
  api.subscribePreviewFrames.mockResolvedValue(() => {})
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('useSimulatorFeed', () => {
  it('starts the preview of the last effect selected, once selection settles', async () => {
    const f = feed()

    for (const id of ['Rain', 'Wave', 'Bubbles']) {
      f.previewed.value = id
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
    }
    expect(api.startPreview).not.toHaveBeenCalled()

    await vi.advanceTimersByTimeAsync(80)
    // With its settings and the parameters reading a signal, as the keyboard would run it.
    expect(api.startPreview.mock.calls).toEqual([
      [keyboard, 'Bubbles', { speed: 1 }, { colour: 'signal:status' }],
    ])
    // Every start builds a new channel: the simulator subscribes again after it.
    expect(api.subscribePreviewFrames).toHaveBeenCalledTimes(1)
  })

  it('borrows the default layout when there is no device', async () => {
    const f = feed()

    f.device.value = null
    f.previewed.value = 'Rain'
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)

    expect(api.startPreview).toHaveBeenCalledWith(
      null,
      'Rain',
      { speed: 1 },
      { colour: 'signal:status' },
    )
  })

  it('shows the device frames, and stops the preview at once, when the effect runs there', async () => {
    const f = feed()
    f.previewed.value = 'Rain'
    await nextTick()
    await vi.advanceTimersByTimeAsync(100)

    f.showsDevice.value = true
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)

    expect(api.subscribeFrames).toHaveBeenCalledWith(keyboard, expect.any(Function))
    expect(api.stopPreview).toHaveBeenCalled()
    expect(api.startPreview).not.toHaveBeenCalled()
  })

  it('starts the preview again for new code under the same name', async () => {
    const f = feed()
    f.previewed.value = 'Rain'
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)

    f.result.restartPreview()
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)

    expect(api.startPreview).toHaveBeenCalledTimes(2)
  })

  it('reports a preview that does not start', async () => {
    const f = feed()
    api.startPreview.mockRejectedValueOnce('effect not ready')

    f.previewed.value = 'Rain'
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)

    expect(f.onError).toHaveBeenCalledWith('effect not ready')
    expect(api.subscribePreviewFrames).not.toHaveBeenCalled()
  })

  it('stops the preview with the screen, including one still waiting to start', async () => {
    const f = feed()
    f.previewed.value = 'Rain'
    await nextTick()
    api.stopPreview.mockClear()

    f.unmount()
    await vi.advanceTimersByTimeAsync(180)

    expect(api.stopPreview).toHaveBeenCalledTimes(1)
    expect(api.startPreview).not.toHaveBeenCalled()
  })
})

describe('a region of a split device', () => {
  const lid = { ...keyboard, region: 'lid' }
  const layout = { name: 'board', rows: 1, cols: 3, frameLen: 3, keys: [] }

  /** What the mocks were handed to push frames with. */
  function channels() {
    let device: ((frame: Uint8Array) => void) | null = null
    let preview: ((frame: Uint8Array) => void) | null = null
    api.subscribeFrames.mockImplementation(async (_d: unknown, on: (frame: Uint8Array) => void) => {
      device = on
      return () => {}
    })
    api.subscribePreviewFrames.mockImplementation(async (on: (frame: Uint8Array) => void) => {
      preview = on
      return () => {}
    })
    return {
      device: (bytes: number[]) => device?.(Uint8Array.from(bytes)),
      preview: (bytes: number[]) => preview?.(Uint8Array.from(bytes)),
    }
  }

  function regionFeed(loop: string | null, dark = false) {
    const deviceLoop = ref<string | null>(loop)
    const mounted = withSetup(() =>
      useSimulatorFeed({
        layout: () => layout,
        device: () => lid,
        showsDevice: () => false,
        focus: () => [1],
        dark: () => dark,
        deviceLoop: () => deviceLoop.value,
        previewed: () => 'Rain',
        params: () => ({}),
        onError: vi.fn(),
      }),
    )
    return { deviceLoop, ...mounted }
  }

  it('previews on the region, laid over the frames the device shows', async () => {
    const push = channels()
    const f = regionFeed('lid=shipped:Breathing|')
    await vi.advanceTimersByTimeAsync(180)

    expect(api.startPreview).toHaveBeenCalledWith(lid, 'Rain', {}, {})
    expect(api.subscribeFrames).toHaveBeenCalledWith(keyboard, expect.any(Function))

    push.device([10, 0, 0, 20, 0, 0, 30, 0, 0])
    // Black outside the region, as Rust sends it.
    push.preview([0, 0, 0, 0, 0, 99, 0, 0, 0])

    expect(f.result.frame.value).toEqual([
      [10, 0, 0],
      [0, 0, 99],
      [30, 0, 0],
    ])
  })

  it('keeps the other regions as they are when nothing of it can be drawn', async () => {
    const push = channels()
    const f = regionFeed('lid=shipped:Breathing|', true)
    await vi.advanceTimersByTimeAsync(180)
    push.device([10, 0, 0, 20, 0, 0, 30, 0, 0])
    expect(f.result.frame.value).toEqual([
      [10, 0, 0],
      [0, 0, 0],
      [30, 0, 0],
    ])
  })

  it('leaves the other regions black while the device runs nothing', async () => {
    const push = channels()
    const f = regionFeed(null)
    await vi.advanceTimersByTimeAsync(180)

    expect(api.subscribeFrames).not.toHaveBeenCalled()
    push.preview([0, 0, 0, 0, 0, 99, 0, 0, 0])

    expect(f.result.frame.value).toEqual([
      [0, 0, 0],
      [0, 0, 99],
      [0, 0, 0],
    ])
  })

  it('follows the device loop again when it is started again', async () => {
    channels()
    const f = regionFeed('lid=shipped:Breathing|')
    await vi.advanceTimersByTimeAsync(180)

    f.deviceLoop.value = 'lid=shipped:Starry night|'
    await nextTick()

    expect(api.subscribeFrames).toHaveBeenCalledTimes(2)
  })

  it('previews a stack instead of one effect, and starts it again only when its key changes', async () => {
    const device = ref<DeviceRef | null>(keyboard)
    const layers = [{ id: 'a', effect: 'shipped:Rain', mask: { group: 'wasd' } }]
    const stack = ref<PreviewedStack | null>({
      key: 'one',
      base: { effect: 'shipped:Wave', params: { speed: 1 }, bindings: {} },
      layers,
    })
    withSetup(() =>
      useSimulatorFeed({
        layout: () => null,
        device: () => device.value,
        showsDevice: () => false,
        previewed: () => null,
        previewedStack: () => stack.value,
        params: () => ({}),
        onError: vi.fn(),
      }),
    )
    await vi.advanceTimersByTimeAsync(180)
    expect(layersApi.startPreviewStack.mock.calls).toEqual([
      [keyboard, { effect: 'shipped:Wave', params: { speed: 1 }, bindings: {} }, layers],
    ])
    expect(api.startPreview).not.toHaveBeenCalled()
    expect(api.subscribePreviewFrames).toHaveBeenCalledTimes(1)

    // A look moved: the same key, nothing restarts.
    stack.value = { ...stack.value!, layers: [{ ...layers[0], opacity: 50 }] }
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)
    expect(layersApi.startPreviewStack).toHaveBeenCalledTimes(1)

    // Only this layer: no base, another key.
    stack.value = { key: 'solo', base: null, layers }
    await nextTick()
    await vi.advanceTimersByTimeAsync(180)
    expect(layersApi.startPreviewStack).toHaveBeenLastCalledWith(keyboard, null, layers)

    stack.value = null
    await nextTick()
    expect(api.stopPreview).toHaveBeenCalled()
  })
})

describe('a picked scene', () => {
  let unmount = () => {}
  afterEach(() => unmount())

  const board = { name: 'board', rows: 1, cols: 1, frameLen: 1, keys: [] }

  function sceneFeed() {
    const picked = ref<string | null>(null)
    const dark = ref(false)
    const start = vi.fn((_name: string) => Promise.resolve())
    const mounted = withSetup(() =>
      useSimulatorFeed({
        layout: () => board,
        dark: () => dark.value,
        device: () => keyboard,
        // Its base is the effect that runs.
        showsDevice: () => true,
        previewed: () => 'Rain',
        previewedStack: () => ({ key: 'stack', base: null, layers: [] }),
        previewedScene: () => {
          const name = picked.value
          return name === null ? null : { key: name, start: () => start(name) }
        },
        params: () => ({}),
        onError: vi.fn(),
      }),
    )
    const settle = async () => {
      await nextTick()
      await vi.advanceTimersByTimeAsync(180)
    }
    unmount = mounted.unmount
    return { picked, dark, start, settle, ...mounted }
  }

  it('is previewed in the place of the device, the effect and the stack', async () => {
    const leave = vi.fn()
    api.subscribeFrames.mockResolvedValue(leave)
    const f = sceneFeed()
    await f.settle()
    expect(f.start).not.toHaveBeenCalled()
    expect(leave).not.toHaveBeenCalled()

    f.picked.value = 'Calm'
    await f.settle()
    expect(f.start.mock.calls).toEqual([['Calm']])
    // The keyboard's own picture gives way, though its effect is the one running.
    expect(leave).toHaveBeenCalledTimes(1)
    expect(api.startPreview).not.toHaveBeenCalled()
    expect(layersApi.startPreviewStack).not.toHaveBeenCalled()
    expect(api.subscribePreviewFrames).toHaveBeenCalledTimes(1)
  })

  it('is black when nothing of it can be drawn, not the scene before', async () => {
    let send = (_: Uint8Array) => {}
    api.subscribePreviewFrames.mockImplementation(async (on: typeof send) => {
      send = on
      return () => {}
    })
    const f = sceneFeed()
    f.picked.value = 'Calm'
    await f.settle()
    send(new Uint8Array([9, 9, 9]))
    expect(f.result.frame.value).toEqual([[9, 9, 9]])
    f.dark.value = true
    expect(f.result.frame.value).toEqual([[0, 0, 0]])
    // Nor while the next one starts.
    await nextTick()
    f.dark.value = false
    f.picked.value = 'Other'
    await nextTick()
    expect(f.result.frame.value).toEqual([[0, 0, 0]])
  })

  it('is previewed again for another scene, and when what it holds changed', async () => {
    const f = sceneFeed()
    f.picked.value = 'Calm'
    await f.settle()
    f.picked.value = 'Calm, faster'
    await f.settle()
    f.result.restartPreview()
    await f.settle()
    expect(f.start.mock.calls).toEqual([['Calm'], ['Calm, faster'], ['Calm, faster']])
  })
})
