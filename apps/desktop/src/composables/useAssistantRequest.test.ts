import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { McpRequest } from '../api/candeo'
import { withSetup } from '../test/withSetup'

const api = vi.hoisted(() => ({
  answerMcpRequest: vi.fn(),
  mcpRequest: vi.fn(),
  onMcpRequestChanged: vi.fn(),
  logFromWebview: vi.fn(() => Promise.resolve()),
}))
vi.mock('../api/candeo', () => api)

import { useAssistantRequest } from './useAssistantRequest'

const asking = (id: number): McpRequest => ({
  id,
  assistant: 'Claude Code',
  change: { kind: 'deletePreset', effect: 'user:Rain', preset: 'Calm' },
  drawing: null,
})

const settled = () => new Promise((done) => setTimeout(done))
let changed: () => void

beforeEach(() => {
  vi.clearAllMocks()
  api.answerMcpRequest.mockResolvedValue(true)
  api.onMcpRequestChanged.mockImplementation((handler: () => void) => {
    changed = handler
    return Promise.resolve(() => {})
  })
})

let leave = () => {}
afterEach(() => leave())

async function shown() {
  const { result, unmount } = withSetup(useAssistantRequest)
  leave = unmount
  await settled()
  return result
}

describe('useAssistantRequest', () => {
  it('shows a request that was waiting before the window loaded', async () => {
    api.mcpRequest.mockResolvedValue(asking(3))
    const { request } = await shown()
    expect(request.value?.id).toBe(3)
  })

  it('listens before it reads, so nothing falls in between', async () => {
    api.mcpRequest.mockImplementation(() => {
      expect(api.onMcpRequestChanged).toHaveBeenCalled()
      return Promise.resolve(null)
    })
    await shown()
    expect(api.mcpRequest).toHaveBeenCalledOnce()
  })

  it('closes when the request ends another way', async () => {
    api.mcpRequest.mockResolvedValueOnce(asking(3)).mockResolvedValueOnce(null)
    const { request } = await shown()
    changed()
    await settled()
    expect(request.value).toBeNull()
  })

  it('never shows one that ended from an answer that comes late', async () => {
    api.mcpRequest.mockResolvedValueOnce(null)
    const { request } = await shown()

    let late!: (r: McpRequest) => void
    api.mcpRequest
      .mockReturnValueOnce(new Promise((done) => (late = done)))
      .mockResolvedValueOnce(null)
    changed()
    changed()
    await settled()
    late(asking(3))
    await settled()
    expect(request.value).toBeNull()
  })

  it('answers the request shown, once', async () => {
    api.mcpRequest.mockResolvedValue(asking(3))
    const { request, answer } = await shown()
    await answer(true, true)
    await answer(false)
    expect(api.answerMcpRequest.mock.calls).toEqual([[3, true, true]])
    expect(request.value).toBeNull()

    // Rust may not have taken it away yet when the next event is read.
    changed()
    await settled()
    expect(request.value).toBeNull()
  })

  it('does not stop asking on a refusal', async () => {
    api.mcpRequest.mockResolvedValue(asking(3))
    const { answer } = await shown()
    await answer(false, true)
    expect(api.answerMcpRequest.mock.calls).toEqual([[3, false, false]])
  })

  it('shows a request again when its answer did not arrive', async () => {
    api.mcpRequest.mockResolvedValue(asking(3))
    api.answerMcpRequest.mockRejectedValue(new Error('unreachable'))
    const { request, answer } = await shown()
    await answer(true)
    expect(request.value?.id).toBe(3)
  })
})
