<script setup lang="ts">
/**
 * What rules add over a device, above its own layers and apart from them
 * (`docs/design/composition.md` §3.6): a line per rule, with the drawing of its
 * keys and whether it draws now. A line only opens the rule, in Games or in
 * Automations: it has no handle, no removal and no settings.
 */
import { computed } from 'vue'

import { useHandMask, type Board } from '../composables/boards'
import { litAt, placeName } from '../composables/place'
import type { RuleLine } from '../composables/ruleLines'
import { t } from '../i18n'
import RegionGlyph from './RegionGlyph.vue'

const props = defineProps<{ lines: readonly RuleLine[]; board: Board }>()

const emit = defineEmits<{ open: [screen: RuleLine['opens']] }>()

const byHand = useHandMask(() =>
  props.lines.map((l) => (l.place === 'byHand' ? { mask: l.rule.layer?.mask, board: props.board } : null)),
)

const rows = computed(() =>
  props.lines.map((line, i) => ({
    line,
    lit: litAt(line.place, props.board, byHand.value[i] ?? null) ?? [],
    says: t(`layers.rules.${line.state}`),
    opens: line.opens === 'games' ? t('layers.rules.openGames') : t('layers.rules.openAutomations'),
  })),
)
</script>

<template>
  <div class="rules" role="group" :aria-label="t('layers.rules.title')">
    <p class="title">{{ t('layers.rules.title') }}</p>
    <button
      v-for="r in rows"
      :key="r.line.rule.id"
      type="button"
      class="line"
      :class="r.line.state"
      :aria-label="`${r.line.name}, ${placeName(r.line.place)}, ${r.says}. ${r.opens}`"
      :title="`${r.line.name} · ${placeName(r.line.place)} · ${r.opens}`"
      @click="emit('open', r.line.opens)"
    >
      <span class="text">
        <span class="name">{{ r.line.name }}</span>
        <span class="says">
          <RegionGlyph size="line" :layout="board.layout" :positions="r.lit" />
          {{ r.says }}
        </span>
      </span>
      <svg
        class="go"
        viewBox="0 0 12 12"
        width="12"
        height="12"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        stroke-width="1.6"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <path d="M4.5 2.5 8 6l-3.5 3.5" />
      </svg>
    </button>
  </div>
</template>

<style scoped>
.rules {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 2px var(--gap-1) var(--gap-1);
}

.title {
  padding: 0 var(--gap-2);
  color: var(--text-faint);
  font-size: 11px;
}

/* A dashed frame: listed with the layers, not one of them. */
.line {
  display: flex;
  gap: var(--gap-2);
  align-items: center;
  min-height: 32px;
  padding: 4px var(--gap-2);
  border: 1px dashed var(--line-strong);
  border-radius: var(--r-md);
  text-align: left;
}

.line:hover {
  background: var(--raised-2);
}

.text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.name {
  overflow: hidden;
  font-size: 13px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.says {
  display: flex;
  gap: 6px;
  align-items: center;
  color: var(--text-muted);
  font-size: 12px;
}

.drawn .says {
  color: var(--accent);
}

.go {
  flex: none;
  color: var(--text-faint);
}
</style>
