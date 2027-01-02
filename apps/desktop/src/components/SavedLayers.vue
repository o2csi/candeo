<script setup lang="ts">
/**
 * *Your layers*, above the effects in the gallery while the target is a layer
 * or *Add a layer* (`docs/design/layers-ui.md` §5.3); *Your lighting* while it is
 * the base (`docs/design/scenes.md`), without mask nor look.
 *
 * Each item: the effect's swatch framed in dashes — a layer, not an effect —
 * its name, then its effect, what its mask lights here, drawn, and its look. Picking one previews
 * it whole in the selected row's place; nothing is written until the sending
 * button puts a copy there. Its ⋯ menu, shown on hover and focus and always in
 * the DOM, renames or deletes it, or updates a scene; a deletion leaves *Undo* in the item's place
 * until the next change.
 */
import type { KeyInfo, OutlinePart } from '../api/types'
import type { MenuItem, SavedLayerView } from '../composables/layers'
import { t } from '../i18n'
import ActionsMenu from './ActionsMenu.vue'
import EffectSwatch from './EffectSwatch.vue'
import RegionGlyph from './RegionGlyph.vue'

/** What an item shows; a scene has no mask nor look to draw. */
type Item = Pick<SavedLayerView, 'name' | 'line' | 'effect' | 'swatch' | 'pressed'> &
  Partial<Pick<SavedLayerView, 'look' | 'lit'>>

const props = defineProps<{
  title: string
  /** A button beside the title. */
  action?: string
  items: readonly Item[]
  /** The ⋯ menu's name for an item. */
  actions: (name: string) => string
  menu: readonly MenuItem[]
  /** What is said of the one just deleted. */
  gone: (name: string) => string
  /** The selected target's layout, for the drawing of each mask. */
  layout: { keys: readonly KeyInfo[]; outline?: readonly OutlinePart[] } | null
  /** The one just deleted, at its place in the list, until the next change. */
  deleted: { at: number; name: string } | null
}>()

const emit = defineEmits<{
  pick: [name: string]
  act: [name: string, action: string]
  undo: []
  action: []
}>()

/** The items with the deleted one's *Undo* where it stood. */
function rows(): Array<Item | { deleted: string }> {
  const out: Array<Item | { deleted: string }> = [...props.items]
  if (props.deleted) out.splice(Math.min(props.deleted.at, out.length), 0, { deleted: props.deleted.name })
  return out
}
</script>

<template>
  <section class="saved" :aria-labelledby="'saved-layers-title'">
    <div class="head">
      <p id="saved-layers-title" class="title">{{ title }}</p>
      <button v-if="action" type="button" class="action" @click="emit('action')">{{ action }}</button>
    </div>
    <template v-for="(row, i) in rows()" :key="'deleted' in row ? `deleted-${i}` : `item-${row.name}`">
      <div v-if="'deleted' in row" class="gone" role="status">
        <span>{{ gone(row.deleted) }}</span>
        <button type="button" class="undo" @click="emit('undo')">{{ t('layers.saved.undo') }}</button>
      </div>
      <div v-else class="item" :class="{ selected: row.pressed }">
        <button
          type="button"
          class="pick"
          :aria-pressed="row.pressed"
          :aria-label="`${row.name}, ${row.line}`"
          :title="row.look ? `${row.effect} · ${row.look}` : row.line"
          @click="emit('pick', row.name)"
        >
          <EffectSwatch class="mark" :colors="row.swatch" />
          <span class="text">
            <span class="name">{{ row.name }}</span>
            <span class="line">
              <template v-if="row.lit">
                {{ row.effect }}
                <RegionGlyph size="line" :layout="layout" :positions="row.lit" />
                {{ row.look }}
              </template>
              <template v-else>{{ row.line }}</template>
            </span>
          </span>
        </button>
        <ActionsMenu
          class="item-menu"
          :label="actions(row.name)"
          :items="menu"
          @pick="(id) => emit('act', row.name, id)"
        />
      </div>
    </template>
  </section>
</template>

<style scoped>
.saved {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-bottom: var(--gap-3);
}

.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--gap-2);
  margin: 0 var(--gap-2) var(--gap-1);
}

.title {
  margin: 0;
  color: var(--text-faint);
  font-size: 10px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.item {
  display: flex;
  gap: 2px;
  align-items: center;
  border: 1px solid transparent;
  border-radius: var(--r-md);
}

.item.selected {
  background: var(--raised-2);
  border-color: var(--accent);
}

.pick {
  display: flex;
  flex: 1;
  gap: var(--gap-2);
  align-items: center;
  min-width: 0;
  min-height: 36px;
  padding: 4px var(--gap-2);
  border-radius: var(--r-md);
  text-align: left;
}

.pick:hover {
  background: var(--raised-2);
}

/* Framed in dashes: a layer, effect and look together, not an effect alone. */
.pick .mark {
  outline: 1px dashed var(--line-strong);
  outline-offset: 2px;
  pointer-events: none;
}

.text {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.name,
.line {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.name {
  font-size: 13px;
}

.line {
  color: var(--text-muted);
  font-size: 11px;
}

.line :deep(.rglyph) {
  margin: 0 3px;
  vertical-align: -2px;
}

/* Shown on hover and focus, always in the DOM for Tab. */
.item-menu {
  margin-right: 4px;
  opacity: 0;
}

.item:hover .item-menu,
.item:focus-within .item-menu {
  opacity: 1;
}

.gone {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--gap-2);
  min-height: 36px;
  padding: 0 var(--gap-2);
  border-radius: var(--r-md);
  background: var(--raised-2);
  color: var(--text-muted);
  font-size: 12px;
}

.action {
  min-height: 24px;
  padding: 2px 6px;
  color: var(--accent);
  font-size: 12px;
}

.undo {
  min-height: 24px;
  padding: 2px 6px;
  color: var(--accent);
  font-weight: 500;
}
</style>
