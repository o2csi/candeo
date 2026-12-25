import { describe, expect, it, vi } from 'vitest'

import { choiceAfter, UNREAD, versionUnder } from './fileVersion'

const refusal = (code: string) => ({ code, params: { name: 'Rain' } })

describe('versionUnder', () => {
  it('is what the file holds, unless a draft was written over another version', () => {
    expect(versionUnder('now', null)).toBe('now')
    expect(versionUnder('now', { over: 'before' })).toBe('before')
  })

  it('stays unknown for a draft that does not say, for its save to ask', () => {
    expect(versionUnder('now', { over: null })).toBeNull()
  })
})

describe('choiceAfter', () => {
  it('offers the version the file holds now when it changed', async () => {
    const read = vi.fn().mockResolvedValue('the new code')
    expect(await choiceAfter(refusal('effectFileChanged'), read)).toEqual({
      kind: 'changed',
      version: 'the new code',
    })
  })

  it('offers to create the effect again when its file is gone, reading nothing', async () => {
    const read = vi.fn()
    expect(await choiceAfter(refusal('effectNotFound'), read)).toEqual({ kind: 'gone' })
    expect(read).not.toHaveBeenCalled()
  })

  it('sees a file that went between the refusal and the reading', async () => {
    const read = vi.fn().mockRejectedValue(refusal('effectNotFound'))
    expect(await choiceAfter(refusal('effectFileChanged'), read)).toEqual({ kind: 'gone' })
  })

  it('asks about a file never read as about one that changed', async () => {
    expect(await choiceAfter(UNREAD, () => Promise.resolve('what it holds'))).toEqual({
      kind: 'changed',
      version: 'what it holds',
    })
  })

  it('leaves every other failure to be shown', async () => {
    const read = vi.fn()
    expect(await choiceAfter(refusal('effectExists'), read)).toBeNull()
    expect(await choiceAfter(new Error('line 3'), read)).toBeNull()
    expect(await choiceAfter('no', read)).toBeNull()
    expect(read).not.toHaveBeenCalled()
  })

  it('passes on what keeps the file from being read', async () => {
    const locked = refusal('unexpected')
    const read = () => Promise.reject(locked)
    await expect(choiceAfter(refusal('effectFileChanged'), read)).rejects.toBe(locked)
  })
})
