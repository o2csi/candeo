<script setup lang="ts">
/**
 * Where a rule draws, in its sentence: *over my lighting*, with the drawing of
 * its keys, or *in place of my lighting*. The chip opens the choice.
 */
import { computed, ref, watch } from 'vue'

import type { Rule } from '../api/candeo'
import type { Blend } from '../api/layers'
import { useHandMask } from '../composables/boards'
import { litAt, ownMask, placeName, placeOf, type Board, type Place } from '../composables/place'
import { t } from '../i18n'
import PlacePicker from './PlacePicker.vue'
import RegionGlyph from './RegionGlyph.vue'

const props = defineProps<{ rule: Rule; boards: readonly Board[] }>()

const emit = defineEmits<{ place: [place: Place]; keys: [keys: string[]]; blend: [blend: Blend]; opacity: [value: number] }>()

const place = computed(() => placeOf(props.rule))
const text = computed(() => (place.value === 'replace' ? t('place.inPlace') : t('place.over')))
/** Read out in full: the drawing's name follows. */
const label = computed(() =>
  place.value === 'replace' ? text.value : `${text.value}, ${placeName(place.value)}`,
)
const own = useHandMask(() =>
  ownMask(place.value) ? props.boards.map((board) => ({ mask: props.rule.layer?.mask, board })) : [],
)
const drawings = computed(() =>
  place.value === 'replace'
    ? []
    : props.boards.map((board, i) => ({
        board,
        lit: litAt(place.value, board, own.value[i] ?? null) ?? [],
      })),
)

const chip = ref<HTMLDetailsElement | null>(null)
/** A choice right under the window's edge is brought into view when it opens. */
const open = ref(false)
watch(
  open,
  (now) => {
    if (now) chip.value?.querySelector('.choice')?.scrollIntoView({ block: 'nearest' })
  },
  // The choice is mounted by the same change.
  { flush: 'post' },
)
</script>

<template>
  <details ref="chip" class="chip" @toggle="open = chip?.open ?? false">
    <summary :aria-label="label" :title="place === 'replace' ? undefined : placeName(place)">
      {{ text }}
      <RegionGlyph
        v-for="d in drawings"
        :key="`${d.board.vid}:${d.board.pid}`"
        size="line"
        :layout="d.board.layout"
        :positions="d.lit"
      />
    </summary>
    <div v-if="open" class="choice">
      <PlacePicker
        :rule="rule"
        :boards="boards"
        screen="automations"
        @place="emit('place', $event)"
        @keys="emit('keys', $event)"
        @blend="emit('blend', $event)"
        @opacity="emit('opacity', $event)"
      />
    </div>
  </details>
</template>

<style scoped>
.chip {
  position: relative;
  display: inline-block;
}

summary {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  list-style: none;
  padding: 3px var(--gap-2);
  border-radius: var(--r-md);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
}

summary::-webkit-details-marker {
  display: none;
}

summary:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.choice {
  position: absolute;
  z-index: 10;
  top: calc(100% + 4px);
  left: 0;
  width: min(500px, 70vw);
  padding: var(--gap-3);
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  box-shadow: 0 6px 20px rgb(0 0 0 / 18%);
}
</style>
