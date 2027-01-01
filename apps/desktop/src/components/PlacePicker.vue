<script setup lang="ts">
/**
 * Where a rule draws, asked the same way in Automations and on a game's card
 * (`docs/design/composition.md` §3.6): with the user's lighting underneath or
 * in its place, and under the first, on which keys.
 *
 * The keys are chosen on drawings, one for each keyboard of the rule and each
 * from that keyboard's own layout, as a layer's mask is (`MaskPicker.vue`): a
 * name says what is lit, read out and on hover, never beside the drawing.
 */
import { computed, nextTick, ref, useId, watch } from 'vue'

import type { Rule } from '../api/candeo'
import type { Blend } from '../api/layers'
import { useHandMask } from '../composables/boards'
import { BLENDS, blendName, blendOf, blendSentence, opacityOf } from '../composables/layers'
import { keysAt, litAt, ownMask, placeName, placeOf, placesOver, type Board, type Place } from '../composables/place'
import { joinNames, t } from '../i18n'
import KeysChoice from './KeysChoice.vue'
import RegionGlyph from './RegionGlyph.vue'

const props = defineProps<{
  rule: Rule
  /** The keyboards of the rule, in its order. */
  boards: readonly Board[]
  screen: 'games' | 'automations'
}>()

const emit = defineEmits<{
  place: [place: Place]
  /** Keys chosen one by one, by scancode. */
  keys: [keys: string[]]
  blend: [blend: Blend]
  opacity: [value: number]
}>()

const uid = useId()

const current = computed(() => placeOf(props.rule))
const over = computed(() => placesOver(props.rule, props.boards, props.screen))

const own = useHandMask(() =>
  ownMask(current.value) ? props.boards.map((board) => ({ mask: props.rule.layer?.mask, board })) : [],
)

const drawn = computed(() =>
  over.value.map((place) => ({
    place,
    boards: props.boards.map((board, i) => ({
      board,
      lit: litAt(place, board, own.value[i] ?? null),
    })),
  })),
)

/** What the place in force lights on each keyboard. */
const here = computed(() => drawn.value.find((d) => d.place === current.value)?.boards ?? [])

/** Whether a keyboard of the rule has keys a rule can name. */
const choosable = computed(() =>
  props.boards.some((b) => b.layout?.keys.some((k) => k.scancode !== undefined)),
)

/** The keys a choice starts from, `null` while none is made. */
const choosing = ref<string[] | null>(null)
const choose = ref<HTMLButtonElement | null>(null)

function startChoosing(): void {
  // The whole keyboard starts from nothing chosen: choosing is narrowing it.
  choosing.value = current.value === 'whole' ? [] : keysAt(here.value)
}

async function endChoosing(keys: string[] | null): Promise<void> {
  if (keys) emit('keys', keys)
  choosing.value = null
  await nextTick()
  choose.value?.focus()
}

// Another place chosen meanwhile, the choice would start from keys gone.
watch(current, () => (choosing.value = null))

/** The keyboards with none of the keys chosen: the rule draws nothing there. */
const dark = computed(() =>
  here.value
    .filter((b) => b.lit?.length === 0)
    .map((b) => b.board.name),
)

/** The slider's value while it moves: a rule is written once, when it is let go. */
const sliding = ref<number | null>(null)
const opacity = computed(() => sliding.value ?? opacityOf({ opacity: props.rule.layer?.opacity ?? undefined }))
const blend = computed(() => blendOf({ blend: props.rule.layer?.blend ?? undefined }))

function onOpacity(e: Event): void {
  sliding.value = null
  emit('opacity', Number((e.target as HTMLInputElement).value))
}
</script>

<template>
  <fieldset class="place">
    <div class="segs" role="radiogroup" :aria-label="t('place.question')">
      <label v-if="over.length" class="seg" :class="{ on: current !== 'replace' }">
        <input
          type="radio"
          class="radio"
          :name="`${uid}-answer`"
          :checked="current !== 'replace'"
          @change="emit('place', over[0])"
        />
        {{ t('place.keep') }}
      </label>
      <label class="seg" :class="{ on: current === 'replace' }">
        <input
          type="radio"
          class="radio"
          :name="`${uid}-answer`"
          :checked="current === 'replace'"
          @change="emit('place', 'replace')"
        />
        {{ t('place.replace') }}
      </label>
    </div>

    <KeysChoice
      v-if="current !== 'replace' && choosing"
      :boards="boards"
      :start="choosing"
      @done="endChoosing"
      @cancel="endChoosing(null)"
    />
    <template v-else-if="current !== 'replace'">
      <div class="tiles" role="radiogroup" :aria-label="t('place.where')">
        <label
          v-for="d in drawn"
          :key="d.place"
          class="tile"
          :class="{ on: d.place === current }"
          :title="placeName(d.place)"
        >
          <input
            type="radio"
            class="radio"
            :name="`${uid}-where`"
            :checked="d.place === current"
            :aria-label="placeName(d.place)"
            @change="emit('place', d.place)"
          />
          <RegionGlyph
            v-for="b in d.boards"
            :key="`${b.board.vid}:${b.board.pid}`"
            size="tile"
            :layout="b.board.layout"
            :positions="b.lit ?? []"
          />
        </label>
      </div>
      <button v-if="choosable" ref="choose" type="button" class="choose" @click="startChoosing">
        {{ t('layers.mask.chooseKeys') }}
      </button>
      <p v-if="dark.length" class="dark" role="status">
        {{ t('place.dark', { names: joinNames(dark) }) }}
      </p>

      <div class="look">
        <span :id="`${uid}-blend`" class="label">{{ t('layers.look.blend') }}</span>
        <div>
          <div class="segs" role="radiogroup" :aria-labelledby="`${uid}-blend`" :aria-describedby="`${uid}-says`">
            <label v-for="b in BLENDS" :key="b" class="seg" :class="{ on: blend === b }">
              <input
                type="radio"
                class="radio"
                :name="`${uid}-blend`"
                :checked="blend === b"
                @change="emit('blend', b)"
              />
              {{ blendName(b) }}
            </label>
          </div>
          <p v-if="BLENDS.includes(blend)" :id="`${uid}-says`" class="says">{{ blendSentence(blend) }}</p>
        </div>
        <label class="label" :for="`${uid}-opacity`">{{ t('layers.look.opacity') }}</label>
        <div class="opacity">
          <input
            :id="`${uid}-opacity`"
            type="range"
            min="0"
            max="100"
            step="1"
            :value="opacity"
            @input="sliding = Number(($event.target as HTMLInputElement).value)"
            @change="onOpacity"
          />
          <span class="value">{{ t('effects.percent', { n: opacity }) }}</span>
        </div>
      </div>
    </template>
  </fieldset>
</template>

<style scoped>
.place {
  display: flex;
  flex-direction: column;
  gap: var(--gap-3);
  min-width: 0;
  margin: 0;
  padding: 0;
  border: 0;
}

.segs {
  display: inline-flex;
  flex-wrap: wrap;
  align-self: flex-start;
  overflow: hidden;
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
}

.seg {
  position: relative;
  display: inline-flex;
  align-items: center;
  min-height: 30px;
  padding: 4px var(--gap-3);
  font-size: 13px;
  cursor: pointer;
}

.seg + .seg {
  border-left: 1px solid var(--line);
}

.seg.on {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.seg:focus-within {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.tiles {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

/* The keyboards of one choice side by side, wrapping when the rule has many. */
.tile {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  align-items: center;
  padding: 8px;
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  background: var(--raised);
  cursor: pointer;
}

.tile:hover {
  background: var(--raised-2);
}

.tile.on {
  background: var(--accent-soft);
  border-color: var(--accent);
  box-shadow: inset 0 0 0 1px var(--accent);
}

.tile :deep(.rglyph) {
  color: var(--text-muted);
}

.tile.on :deep(.rglyph) {
  color: var(--accent);
}

.tile:focus-within {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

/* The radio is read out and takes the arrows; the label or the drawing is what is seen. */
.radio {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
}

.choose {
  align-self: flex-start;
  min-height: 28px;
  padding: 4px var(--gap-2);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  color: var(--text);
  font-size: 13px;
}

.choose:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.dark {
  margin: 0;
  color: var(--warn);
  font-size: 12px;
}

.look {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: var(--gap-2) var(--gap-3);
  align-items: start;
}

.label {
  padding-top: 6px;
  color: var(--text-muted);
  font-size: 13px;
}

.says {
  margin: 6px 0 0;
  color: var(--text-muted);
  font-size: 12px;
}

.opacity {
  display: flex;
  gap: var(--gap-3);
  align-items: center;
  min-height: 30px;
}

.opacity input {
  flex: 0 1 240px;
  accent-color: var(--accent);
}

.value {
  min-width: 44px;
  font-family: var(--font-mono);
  font-size: 13px;
}

.place:disabled {
  opacity: 0.7;
}

.place:disabled .seg,
.place:disabled .tile {
  cursor: not-allowed;
}
</style>
