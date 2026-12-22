import { nextTick, ref } from 'vue'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const resolveMask = vi.fn()
vi.mock('../api/candeo', () => ({}))
vi.mock('../api/layers', () => ({ resolveMask: (...args: unknown[]) => resolveMask(...args) }))

import { useHandMask, type Board } from './boards'

const board = (pid: number): Board => ({ vid: 1, pid, name: '', layout: null, groups: null })
const settled = async () => {
  for (let i = 0; i < 5; i++) await nextTick()
}

describe('what a mask set by hand lights', () => {
  beforeEach(() => void resolveMask.mockReset())

  it('is asked once for a mask, however often the view reads its rules again', async () => {
    resolveMask.mockResolvedValue([4])
    const status = ref(0)
    const lit = useHandMask(() => (status.value, [{ mask: { keys: ['29'] }, board: board(1) }]))
    await settled()
    status.value++
    await settled()
    expect(lit.value).toEqual([[4]])
    expect(resolveMask).toHaveBeenCalledTimes(1)
  })

  it('is unknown on another keyboard until that one answers', async () => {
    resolveMask.mockResolvedValueOnce([4]).mockReturnValueOnce(new Promise(() => {}))
    const pid = ref(1)
    const lit = useHandMask(() => [{ mask: { keys: ['29'] }, board: board(pid.value) }])
    await settled()
    expect(lit.value).toEqual([[4]])
    pid.value = 2
    await settled()
    expect(lit.value).toEqual([])
  })
})
