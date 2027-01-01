import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { UpdateCheck } from '../api/candeo'
import { forgetUpdateCheck, useUpdateCheck } from './useUpdateCheck'

const getUpdateCheck = vi.fn()
const onUpdateChanged = vi.fn()

vi.mock('../api/candeo', () => ({
  getUpdateCheck: () => getUpdateCheck(),
  onUpdateChanged: (then: () => void) => onUpdateChanged(then),
  checkForUpdate: vi.fn(),
}))

vi.mock('../api/journal', () => ({ warn: vi.fn(), message: String }))

function answer(changes: Partial<UpdateCheck>): UpdateCheck {
  return {
    version: '0.4.0',
    available: true,
    store: false,
    enabled: true,
    asking: false,
    offer: null,
    outcome: null,
    ...changes,
  }
}

beforeEach(() => {
  forgetUpdateCheck()
  vi.clearAllMocks()
  onUpdateChanged.mockResolvedValue(() => {})
})

describe('useUpdateCheck', () => {
  it('shows a version found after the window opened', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    const { start, newer } = useUpdateCheck()
    await start()
    expect(newer.value).toBeNull()

    getUpdateCheck.mockResolvedValue(answer({ offer: '0.5.0', outcome: 'newer' }))
    onUpdateChanged.mock.calls[0][0]()
    await vi.waitFor(() => expect(newer.value).toBe('0.5.0'))
  })

  it('follows once, however many screens start it', async () => {
    getUpdateCheck.mockResolvedValue(answer({}))
    await useUpdateCheck().start()
    await useUpdateCheck().start()
    expect(onUpdateChanged).toHaveBeenCalledTimes(1)
  })

  it('drops an answer overtaken by a later one', async () => {
    let late = (_: UpdateCheck) => {}
    getUpdateCheck.mockReturnValueOnce(new Promise((done) => (late = done)))
    getUpdateCheck.mockResolvedValueOnce(answer({ enabled: false }))
    const { start, status } = useUpdateCheck()
    const first = start()
    await vi.waitFor(() => expect(getUpdateCheck).toHaveBeenCalledTimes(1))
    await start()
    late(answer({ enabled: true, offer: '0.5.0' }))
    await first
    expect(status.value).toEqual(answer({ enabled: false }))
  })
})
