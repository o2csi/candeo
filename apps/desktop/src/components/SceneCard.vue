<script setup lang="ts">
/**
 * The card of a picked scene (`docs/design/scenes.md`): its effect's settings,
 * shown and not changed, and its layers, the ones that will not be there with
 * why. In the place of the selected row's card, above *Apply*.
 */
import { computed } from 'vue'
import type { ParamSpec } from '@candeo/effects-api'

import type { HeldSignal } from '../api/candeo'
import { message } from '../api/journal'
import type { ScenePreview } from '../api/scenes'
import { declaredBindings } from '../composables/bindings'
import type { SceneRow } from '../composables/scenes'
import { merge } from '../composables/useSettings'
import { t } from '../i18n'
import DetailCard from './DetailCard.vue'
import EffectParamsForm from './EffectParamsForm.vue'

const props = defineProps<{
  name: string
  swatch: string[]
  /** What the scene is on the selected target; `null` until it is known. */
  shown: ScenePreview | null
  /** Its effect's name, as the gallery says it. */
  effect: string
  /** What its effect declares. */
  specs: Record<string, ParamSpec>
  /** Its layers, the top one first. */
  rows: readonly SceneRow[]
  signals: readonly HeldSignal[]
  receiving: boolean
}>()

const values = computed(() => merge(props.specs, props.shown?.values ?? {}))
const bindings = computed(() => declaredBindings(props.specs, props.shown?.bindings ?? {}))
</script>

<template>
  <DetailCard :kicker="t('scenes.card')" :title="name" :swatch="swatch">
    <template v-if="shown">
      <section v-if="rows.length" class="part">
        <h2>{{ t('scenes.layers') }}</h2>
        <ul>
          <li v-for="row in rows" :key="row.n">
            <span class="n">{{ t('scenes.layer', { n: row.n }) }}</span>
            <span class="what">
              <span :class="{ out: row.problem }">{{ row.name }}</span>
              <span v-if="row.problem" class="problem">{{ row.problem }}</span>
              <span v-if="row.note" class="note">{{ row.note }}</span>
            </span>
          </li>
        </ul>
      </section>
      <section class="part">
        <h2>{{ effect }}</h2>
        <p v-if="shown.refused" class="problem" role="status">{{ message(shown.refused) }}</p>
        <EffectParamsForm
          v-else
          :specs="specs"
          :values="values"
          :bindings="bindings"
          :bindable="true"
          :signals="signals"
          :receiving="receiving"
          :frozen="t('scenes.readOnly')"
          :empty="t('effects.noParams')"
        />
      </section>
    </template>
  </DetailCard>
</template>

<style scoped>
.part {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  padding: var(--gap-3) var(--gap-4);
  border-top: 1px solid var(--line);
}

h2 {
  font-size: 13px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

ul {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  margin: 0;
  padding: 0;
  list-style: none;
}

li {
  display: grid;
  grid-template-columns: 88px minmax(0, 1fr);
  gap: var(--gap-2);
  align-items: baseline;
  font-size: 13px;
}

.n,
.note {
  color: var(--text-muted);
}

.what {
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow-wrap: anywhere;
}

.out {
  color: var(--text-muted);
  text-decoration: line-through;
}

.problem {
  color: var(--warn);
}

.problem,
.note {
  font-size: 12px;
}
</style>
