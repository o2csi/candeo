/**
 * The request waiting for an answer, as Rust holds it.
 *
 * Rust is the one that knows whether a request still waits: the event says only
 * that something changed, and each one reads it again. Listening comes before
 * the first reading, so a request that starts in between is seen either way.
 */

import { onBeforeUnmount, onMounted, shallowRef } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'

import {
  answerMcpRequest,
  mcpRequest,
  onMcpRequestChanged,
  type McpRequest,
} from '../api/candeo'
import { message, warn } from '../api/journal'

export function useAssistantRequest() {
  // Shallow: hundreds of colours a frame, never changed in place.
  const request = shallowRef<McpRequest | null>(null)
  let asked = 0
  let unlisten: UnlistenFn | null = null
  let gone = false
  /** Answered here, and perhaps still in a reading that left before. */
  let answered = 0

  async function read(): Promise<void> {
    const mine = ++asked
    try {
      const waiting = await mcpRequest()
      if (mine !== asked) return
      // The one already shown goes on, its drawing included.
      if (waiting !== null && waiting.id === request.value?.id) return
      request.value = waiting !== null && waiting.id !== answered ? waiting : null
    } catch (e) {
      warn('assistant-request', `not read: ${message(e, 'en')}`, e)
    }
  }

  /** Answers the request shown, which closes. */
  async function answer(agreed: boolean, always = false): Promise<void> {
    const id = request.value?.id
    if (id === undefined) return
    request.value = null
    answered = id
    try {
      await answerMcpRequest(id, agreed, always && agreed)
    } catch (e) {
      warn('assistant-request', `not answered: ${message(e, 'en')}`, e)
      // It still waits: shown again rather than left without an answer.
      answered = 0
      await read()
    }
  }

  /** Coming back on screen: a request may have started or ended unheard. */
  function onVisible(): void {
    if (document.visibilityState === 'visible') void read()
  }

  onMounted(async () => {
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisible)
    const stop = await onMcpRequestChanged(() => void read()).catch(() => null)
    if (gone) return stop?.()
    unlisten = stop
    await read()
  })

  onBeforeUnmount(() => {
    gone = true
    if (typeof document !== 'undefined') document.removeEventListener('visibilitychange', onVisible)
    unlisten?.()
  })

  return { request, answer }
}
