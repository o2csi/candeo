<script setup lang="ts">
/**
 * The keys a rule draws on, chosen on its keyboards
 * (`docs/design/composition.md` §3.6): each drawn from its own layout, a key
 * chosen on one being chosen on all that have it, since a rule names keys by
 * scancode.
 *
 * The gestures are a layer's (`docs/design/layers-ui.md` §4.3), the drawing
 * being the same.
 */
import { computed, nextTick, onMounted, ref } from 'vue'

import type { Rgb } from '../api/types'
import { countText } from '../composables/layers'
import { positionsOfKeys, withKey, type Board } from '../composables/place'
import { t } from '../i18n'
import type { LayoutView } from '../keyboard/layout'
import KeyboardSimulator from './KeyboardSimulator.vue'

const props = defineProps<{ boards: readonly Board[]; start: readonly string[] }>()

const emit = defineEmits<{ done: [keys: string[]]; cancel: [] }>()

const keys = ref<string[]>([...props.start])

/** One grey for every key: what is chosen is said by its outline, not by a light. */
const GREY: Rgb = [60, 60, 66]

const shown = computed(() =>
  props.boards.flatMap((board) => {
    if (!board.layout) return []
    const frameLen = Math.max(0, ...board.layout.keys.map((k) => k.index + 1))
    const layout: LayoutView = { ...board.layout, name: board.name, rows: 0, cols: 0, frameLen }
    return [{ board, layout, frame: Array.from({ length: frameLen }, () => GREY) }]
  }),
)

function paint(board: Board, position: number, on: boolean): void {
  keys.value = withKey(keys.value, board, position, on)
}

function toggle(board: Board, position: number): void {
  paint(board, position, !positionsOfKeys(board, keys.value).includes(position))
}

function done(): void {
  if (keys.value.length > 0) emit('done', keys.value)
}

const root = ref<HTMLElement | null>(null)

// Each drawing takes the focus as it starts: the first keeps it.
onMounted(async () => {
  await nextTick()
  root.value?.querySelector<SVGElement>('[data-key][tabindex="0"]')?.focus()
})
</script>

<template>
  <div ref="root" class="choice" @keydown.esc.prevent="emit('cancel')">
    <div class="bar" role="toolbar" :aria-label="t('layers.select.bar')">
      <span>{{ t('layers.select.hintKeys') }}</span>
      <span class="count" aria-live="polite">{{ countText(keys.length, 'keys') }}</span>
      <span class="spacer" />
      <button type="button" class="ghost" @click="keys = []">{{ t('layers.select.none') }}</button>
      <button type="button" class="ghost" @click="emit('cancel')">{{ t('layers.select.cancel') }}</button>
      <button type="button" class="solid" :disabled="keys.length === 0" @click="done">
        {{ t('layers.select.done') }}
      </button>
    </div>
    <figure v-for="s in shown" :key="`${s.board.vid}:${s.board.pid}`">
      <figcaption v-if="shown.length > 1">{{ s.board.name }}</figcaption>
      <KeyboardSimulator
        :layout="s.layout"
        :frame="s.frame"
        :selecting="positionsOfKeys(s.board, keys)"
        @toggle="(p) => toggle(s.board, p)"
        @paint="(p, on) => paint(s.board, p, on)"
        @done="done"
      />
    </figure>
  </div>
</template>

<style scoped>
.choice {
  display: flex;
  flex-direction: column;
  gap: var(--gap-3);
}

.bar {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  align-items: center;
  font-size: 13px;
}

.count {
  color: var(--text-muted);
}

.spacer {
  flex: 1;
}

figure {
  margin: 0;
}

figcaption {
  margin-bottom: var(--gap-1);
  color: var(--text-muted);
  font-size: 12px;
}

.ghost,
.solid {
  padding: 4px var(--gap-2);
  border-radius: var(--r-md);
  font-size: 13px;
}

.ghost {
  border: 1px solid var(--line-strong);
  color: var(--text-muted);
}

.ghost:hover {
  color: var(--text);
  background: var(--raised-2);
}

.solid {
  background: var(--accent);
  color: var(--accent-ink);
  font-weight: 500;
}

.solid:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
</style>
