<script setup lang="ts">
/**
 * An assistant asks to change something (#386, `docs/design/mcp-server.md`
 * §4.5): what, drawn when there is something to draw, and two buttons.
 *
 * A modal `dialog`, over whatever is open, another dialog and the editor
 * included. It arrives while someone does something else, so nothing agrees by
 * accident: no button has the focus, the one that agrees does nothing for a
 * second, and Escape refuses. It closes when the request ends another way.
 */
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, useId, watch } from 'vue'

import { effectName } from '../api/effectKey'
import { said, type SaidRequest } from '../composables/assistantRequest'
import { useAssistantRequest } from '../composables/useAssistantRequest'
import { named } from '../composables/useEffects'
import { t } from '../i18n'
import { colors } from '../keyboard/engineFrames'
import KeyboardSimulator from './KeyboardSimulator.vue'

/** How long the button that agrees does nothing once the dialog shows. */
const HELD = 1000

const { request, answer } = useAssistantRequest()

const uid = useId()
const dialog = ref<HTMLDialogElement | null>(null)
const heading = ref<HTMLElement | null>(null)
const always = ref(false)
/** Whether the button that agrees acts. */
const ready = ref(false)
/** Whether it did when the pointer went down: a press begun before does not agree. */
let pressed = true
let holding = 0

function hold(): void {
  ready.value = false
  window.clearTimeout(holding)
  holding = window.setTimeout(() => (ready.value = true), HELD)
}

/**
 * The window comes back on screen, or in front of the one that hid it: the
 * second counts from there, the click that brings it back agreeing to nothing.
 */
function onSeen(): void {
  if (document.visibilityState === 'visible' && request.value) hold()
}
document.addEventListener('visibilitychange', onSeen)
window.addEventListener('focus', onSeen)

const words = computed<SaidRequest | null>(() =>
  request.value
    ? said(request.value, (key) => (key.startsWith('hardware:') ? named(key).name : effectName(key)))
    : null,
)

watch(
  () => request.value?.id ?? null,
  async (id) => {
    if (id === null) {
      window.clearTimeout(holding)
      if (dialog.value?.open) dialog.value.close()
      return
    }
    always.value = false
    hold()
    await nextTick()
    // Opened again for another request: on top of what opened meanwhile.
    if (dialog.value?.open) dialog.value.close()
    dialog.value?.showModal()
    heading.value?.focus()
  },
  { immediate: true, flush: 'post' },
)

function agree(): void {
  const meant = ready.value && pressed
  pressed = true
  if (!meant) return
  void answer(true, always.value)
}

function refuse(): void {
  void answer(false)
}

/** Closed by the web view itself, which may skip `cancel`: refused too. */
function onClose(): void {
  if (request.value && !dialog.value?.open) refuse()
}

// ---------------------------------------------------------------- the drawing

const still = window.matchMedia('(prefers-reduced-motion: reduce)')
const at = ref(0)
const frames = shallowRef<ReturnType<typeof colors>[]>([])
let playing = 0

watch(
  () => request.value?.drawing ?? null,
  (drawing) => {
    window.clearInterval(playing)
    at.value = 0
    frames.value = (drawing?.frames ?? []).map((bytes) => colors(bytes))
    if (!drawing || frames.value.length < 2) return
    if (still.matches) {
      // One image, from the middle: many effects start dark.
      at.value = Math.floor(frames.value.length / 2)
      return
    }
    playing = window.setInterval(() => {
      at.value = (at.value + 1) % frames.value.length
    }, drawing.every)
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  document.removeEventListener('visibilitychange', onSeen)
  window.removeEventListener('focus', onSeen)
  window.clearTimeout(holding)
  window.clearInterval(playing)
})
</script>

<template>
  <dialog
    ref="dialog"
    class="dialog"
    :aria-labelledby="`${uid}-title`"
    :aria-describedby="`${uid}-what`"
    @cancel.prevent="refuse"
    @close="onClose"
  >
    <div v-if="words && request" class="body">
      <h2 :id="`${uid}-title`" ref="heading" tabindex="-1">{{ words.title }}</h2>

      <div class="scroll">
        <p class="who">
          {{ t('assistantRequest.askedBy') }} <bdi>{{ words.assistant }}</bdi>
        </p>

        <div :id="`${uid}-what`" class="what">
          <p v-for="sentence in words.sentences" :key="sentence">{{ sentence }}</p>
          <p v-if="words.final" class="final">{{ t('assistantRequest.final') }}</p>
        </div>

        <KeyboardSimulator
          v-if="request.drawing && frames.length"
          class="board"
          :layout="request.drawing.layout"
          :frame="frames[at]"
        />

        <section v-if="words.uses.length">
          <h3>{{ t('assistantRequest.uses') }}</h3>
          <ul>
            <li v-for="(use, i) in words.uses" :key="i">{{ use }}</li>
          </ul>
        </section>

        <section v-if="words.goes.length">
          <h3>{{ t('assistantRequest.goes') }}</h3>
          <ul>
            <li v-for="(part, i) in words.goes" :key="i">{{ part }}</li>
          </ul>
        </section>

        <details v-if="words.settings">
          <summary>{{ words.settings.title }}</summary>
          <p v-if="words.settings.preset">{{ words.settings.preset }}</p>
          <dl v-if="words.settings.rows.length">
            <template v-for="(row, i) in words.settings.rows" :key="i">
              <dt>{{ row.label }}</dt>
              <dd>
                <span v-if="row.colour" class="swatch" :style="{ background: row.colour }" />
                {{ row.value }}
                <span v-if="row.follows" class="follows">{{ row.follows }}</span>
              </dd>
            </template>
          </dl>
        </details>

        <table v-if="words.changes.length">
          <thead>
            <tr>
              <th scope="col">{{ t('assistantRequest.setting') }}</th>
              <th scope="col">{{ t('assistantRequest.before') }}</th>
              <th scope="col">{{ t('assistantRequest.after') }}</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="(row, i) in words.changes" :key="i">
              <th scope="row">{{ row.label }}</th>
              <td v-for="(side, j) in [row.before, row.after]" :key="j">
                <span v-if="side.colour" class="swatch" :style="{ background: side.colour }" />
                {{ side.value }}
                <span v-if="side.follows" class="follows">{{ side.follows }}</span>
              </td>
            </tr>
          </tbody>
        </table>

        <details v-if="words.code !== null">
          <summary>{{ t('assistantRequest.code') }}</summary>
          <pre dir="ltr" tabindex="0">{{ words.code }}</pre>
        </details>
      </div>

      <label v-if="words.lights" class="always">
        <input v-model="always" type="checkbox" />
        {{ t('assistantRequest.always') }}
      </label>

      <div class="buttons">
        <button type="button" class="ghost" @click="refuse">
          {{ t('assistantRequest.refuse') }}
        </button>
        <button
          type="button"
          :class="words.final ? 'solid danger' : 'solid'"
          :aria-disabled="!ready"
          @pointerdown="pressed = ready"
          @keydown="pressed = $event.repeat ? pressed : ready"
          @click="agree"
        >
          {{ words.action }}
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped>
.dialog {
  width: 560px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 32px);
  padding: 0;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow);
  color: var(--text);
}

.dialog::backdrop {
  background: rgb(8 7 12 / 55%);
}

.body {
  display: flex;
  flex-direction: column;
  gap: var(--gap-3);
  max-height: calc(100vh - 34px);
  padding: var(--gap-4);
}

/* The buttons stay in view, whatever the length of what is above. */
.scroll {
  display: flex;
  flex-direction: column;
  gap: var(--gap-3);
  min-height: 0;
  overflow: auto;
}

.scroll > * {
  flex: none;
}

h2 {
  font-size: 17px;
}

/* It takes the focus so that no button does: not a control to show as one. */
h2:focus {
  outline: none;
}

h3 {
  font-size: 13px;
}

.who,
ul,
.what,
details,
table {
  font-size: 13px;
  overflow-wrap: anywhere;
}

.who {
  color: var(--text-muted);
}

.who bdi {
  color: var(--text);
  font-weight: 600;
}

.what {
  display: flex;
  flex-direction: column;
  gap: var(--gap-1);
}

.final {
  font-weight: 600;
}

.board {
  max-height: 200px;
}

ul {
  margin: var(--gap-1) 0 0;
  padding-left: var(--gap-4);
  color: var(--text-muted);
}

summary {
  color: var(--text-muted);
  cursor: pointer;
}

details > :not(summary) {
  margin-top: var(--gap-2);
}

dl {
  display: grid;
  grid-template-columns: minmax(0, auto) minmax(0, 1fr);
  gap: var(--gap-1) var(--gap-3);
  margin: 0;
}

dt {
  color: var(--text-muted);
}

dd {
  margin: 0;
}

table {
  border-collapse: collapse;
}

th,
td {
  padding: var(--gap-1) var(--gap-3) var(--gap-1) 0;
  text-align: start;
  vertical-align: baseline;
}

th {
  color: var(--text-muted);
  font-weight: 400;
}

.follows {
  display: block;
  color: var(--text-muted);
}

.swatch {
  display: inline-block;
  width: 12px;
  height: 12px;
  border: 1px solid var(--line-strong);
  border-radius: 3px;
  vertical-align: -2px;
}

pre {
  max-height: 260px;
  margin-bottom: 0;
  padding: var(--gap-3);
  overflow: auto;
  background: var(--raised-2);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  font-family: var(--font-mono);
  font-size: 12px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  user-select: text;
}

.always {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  font-size: 13px;
}

.buttons {
  display: flex;
  justify-content: flex-end;
  gap: var(--gap-2);
}

.solid,
.ghost {
  min-height: 34px;
  padding: 6px 14px;
  border-radius: var(--r-md);
}

.solid {
  background: var(--accent);
  color: var(--accent-ink);
  font-weight: 600;
}

.solid.danger {
  background: transparent;
  border: 1px solid var(--bad);
  color: var(--bad);
}

.solid[aria-disabled='true'] {
  opacity: 0.45;
  cursor: default;
}

.ghost {
  border: 1px solid var(--line-strong);
  color: var(--text-muted);
}
</style>
