<script setup lang="ts">
/**
 * The settings of the effect a rule runs, in Automations or on its game's card.
 *
 * A drag is kept here until it ends: the form streams values while a slider
 * moves, and writing the file on each would be dozens of writes for one gesture.
 *
 * Only a library effect has settings: a firmware effect has none to show.
 */
import { computed, ref } from 'vue'
import type { ParamValue } from '@candeo/effects-api'

import type { EffectEntry, EffectParams, HeldSignal, Rule } from '../api/candeo'
import { declaredBindings, withBinding } from '../composables/bindings'
import { ruleEffect, ruleValues, withRuleEffect, withoutSettings } from '../composables/rules'
import { t } from '../i18n'
import EffectParamsForm from './EffectParamsForm.vue'

const props = defineProps<{
  rule: Rule
  /** The effect it runs; absent when the library no longer has it. */
  effect: EffectEntry | undefined
  /** The signals held now, suggested to a setting that follows one. */
  signals: HeldSignal[]
  /** Whether Candeo receives signals. */
  receiving: boolean
}>()

const emit = defineEmits<{ change: [to: (rule: Rule) => Rule] }>()

const draft = ref<EffectParams | null>(null)

const specs = computed(() => props.effect?.params ?? {})
const values = computed(() => ruleValues(props.effect, draft.value ?? ruleEffect(props.rule).params))
/** The settings reading a signal, among those the effect still declares. */
const bindings = computed(() => declaredBindings(specs.value, ruleEffect(props.rule).bindings ?? {}))

function onParam(id: string, value: ParamValue): void {
  draft.value = { ...(draft.value ?? ruleEffect(props.rule).params), [id]: value }
}

function onCommit(): void {
  const params = draft.value
  draft.value = null
  if (params) emit('change', (r) => withRuleEffect(r, (e) => ({ ...e, params })))
}

/** Saved at once, like the end of a gesture: a binding changes on a click or a name written. */
function onBind(id: string, source: string | null): void {
  emit('change', (r) => withRuleEffect(r, (e) => withBinding(e, id, source)))
}

function onReset(): void {
  draft.value = null
  emit('change', (r) => withRuleEffect(r, withoutSettings))
}
</script>

<template>
  <EffectParamsForm
    :specs="specs"
    :values="values"
    :bindings="bindings"
    bindable
    :signals="signals"
    :receiving="receiving"
    :frozen="null"
    :empty="t('automations.noSettings')"
    @change="onParam"
    @commit="onCommit"
    @bind="onBind"
    @reset="onReset"
  />
</template>
