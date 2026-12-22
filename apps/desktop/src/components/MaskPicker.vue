<script setup lang="ts">
/**
 * A layer's mask, chosen on drawings of the target itself
 * (`docs/design/layers-ui.md` §4.3, §5.4).
 *
 * One drawing per choice, the keys it lights filled: the whole target, the key
 * groups its layout has, the regions its definition declares, the saved masks,
 * the chosen keys. Where a group sits differs from one keyboard to the next, so
 * it is shown, never described: a drawing's name is only read out, and shown on
 * hover. A saved mask shows the name its author gave it.
 *
 * What lights nothing here is absent, not disabled — but the mask in force is
 * always there, so the picker never shows another than the one the layer has.
 *
 * Native radios, as the blend's: arrows change the mask. *Choose keys…* opens a
 * selection and is a button. The mask in force has a ⋯ menu when it is a saved
 * one or chosen keys; the others are edited by nobody.
 */
import { computed } from 'vue'

import type { Mask, MaskChoices } from '../api/layers'
import type { KeyInfo, OutlinePart } from '../api/types'
import {
  maskKind,
  maskOfValue,
  maskTiles,
  maskValue,
  savedMaskName,
  type MaskAction,
  type MaskContext,
  type MaskPick,
  type MenuItem,
} from '../composables/layers'
import { t } from '../i18n'
import ActionsMenu from './ActionsMenu.vue'
import RegionGlyph from './RegionGlyph.vue'

const props = defineProps<{
  /** Names the radio group, and the label it is read under. */
  id: string
  labelledby: string
  mask: Mask | undefined
  /** The target's layout, which every choice is drawn on. */
  layout: { keys: readonly KeyInfo[]; outline?: readonly OutlinePart[] } | null
  /** Every light of the target: a region's, or the device's. */
  whole: readonly number[]
  /** What this target offers; `null` until Rust answered. */
  choices: MaskChoices | null
  ctx: MaskContext
  /** What the mask in force lights here, `null` while unknown. */
  lit: readonly number[] | null
  /** How many layers and saved layers name the saved mask in force. */
  usage: number
  /** A saved mask just deleted, until the next change: its *Undo* line. */
  deleted: { name: string; count: number } | null
  disabled?: boolean
}>()

const emit = defineEmits<{
  pick: [pick: MaskPick]
  action: [action: MaskAction]
  undo: []
}>()

const current = computed(() => maskValue(props.mask))
const kind = computed(() => maskKind(props.mask))
const zones = computed(() => props.ctx.lights === 'zones')

const tiles = computed(() => maskTiles(props.mask, props.choices, props.ctx, props.whole, props.lit))

const savedName = computed(() =>
  props.mask?.saved ? (savedMaskName(props.mask.saved, props.ctx.savedMasks) ?? '') : '',
)

const menu = computed<{ label: string; note?: string; items: MenuItem[] } | null>(() => {
  const edit = { id: 'edit', label: zones.value ? t('layers.mask.editZones') : t('layers.mask.editKeys') }
  if (kind.value === 'saved' && savedName.value !== '') {
    return {
      label: t('layers.mask.actions', { name: savedName.value }),
      note: t('layers.mask.usedBy', { n: props.usage }, props.usage),
      items: [
        edit,
        { id: 'rename', label: t('layers.mask.rename') },
        { id: 'delete', label: t('layers.mask.delete'), danger: true },
      ],
    }
  }
  if (kind.value === 'chosen') {
    return {
      label: t('layers.mask.actionsChosen'),
      items: [edit, { id: 'saveAs', label: t('layers.mask.saveAs') }],
    }
  }
  return null
})

function onPick(value: string): void {
  const pick = maskOfValue(value)
  if (pick.kind !== 'keep') emit('pick', pick)
}

function onAction(id: string): void {
  if (id === 'edit' || id === 'rename' || id === 'delete' || id === 'saveAs') emit('action', id)
}
</script>

<template>
  <div class="mask">
    <div class="tiles">
      <div class="choices" role="radiogroup" :aria-labelledby="labelledby">
        <label
          v-for="tile in tiles"
          :key="tile.value"
          class="tile"
          :class="{ on: tile.value === current }"
          :title="tile.label"
        >
          <input
            type="radio"
            class="radio"
            :name="id"
            :value="tile.value"
            :checked="tile.value === current"
            :aria-label="tile.label"
            :disabled="disabled"
            @change="onPick(tile.value)"
          />
          <RegionGlyph size="tile" :layout="layout" :positions="tile.positions" />
          <!-- The only name shown: the one its author typed. -->
          <span v-if="tile.name" class="name">{{ tile.name }}</span>
        </label>
      </div>
      <div class="more">
        <button
          type="button"
          class="choose"
          :disabled="disabled"
          @click="emit('pick', { kind: 'choose' })"
        >
          {{ zones ? t('layers.mask.chooseZones') : t('layers.mask.chooseKeys') }}
        </button>
        <ActionsMenu
          v-if="menu"
          :label="menu.label"
          :note="menu.note"
          :items="menu.items"
          :disabled="disabled"
          @pick="onAction"
        />
      </div>
    </div>
    <div v-if="deleted" class="deleted" role="status">
      <span>{{ t('layers.mask.deleted', { name: deleted.name, n: deleted.count }, deleted.count) }}</span>
      <button type="button" class="undo" @click="emit('undo')">{{ t('layers.mask.undo') }}</button>
    </div>
  </div>
</template>

<style scoped>
.mask,
.tiles {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  min-width: 0;
}

.choices {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.tile {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 4px;
  align-items: center;
  justify-content: center;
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

/* The keys lit take the accent in the mask in force: read with its frame, not alone. */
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

/* The radio is read out and takes the arrows; the drawing is what is seen. */
.radio {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
}

.name {
  max-width: 104px;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile.on .name {
  color: var(--text);
}

.more {
  display: flex;
  gap: 6px;
  align-items: center;
}

.choose {
  min-height: 28px;
  padding: 4px var(--gap-2);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  color: var(--text);
  font-size: 13px;
}

.choose:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}

.tile:has(.radio:disabled),
.choose:disabled {
  cursor: not-allowed;
}

.deleted {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  align-items: center;
  align-self: flex-start;
  padding: 4px var(--gap-2);
  border-radius: var(--r-md);
  background: var(--raised-2);
  color: var(--text-muted);
  font-size: 12px;
}

.undo {
  min-height: 24px;
  padding: 2px 6px;
  color: var(--accent);
  font-weight: 500;
}
</style>
