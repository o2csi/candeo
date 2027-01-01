<script setup lang="ts">
/**
 * The name of a signal: typed, or picked in the list of the names known here.
 *
 * The list is Candeo's own rather than a `datalist`: WebView2 draws that one in a
 * window of its own, which closed under the pointer before a name could be picked.
 *
 * An editable combobox as WAI-ARIA has it. A click or the down arrow opens the
 * whole list, typing narrows it; the arrows move in it while the focus stays in
 * the field, Enter picks, Escape closes. A name nobody has sent yet can be typed.
 */
import { computed, nextTick, ref, useId } from 'vue'

import { step, suggestedNames, type NameSuggestion } from '../composables/signals'
import { t } from '../i18n'

const props = defineProps<{
  modelValue: string
  names: readonly NameSuggestion[]
  /** For a `label` outside. */
  id?: string
  /** Its name, when no `label` is shown. */
  label?: string
  placeholder?: string
  invalid?: boolean
  disabled?: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [name: string]
  /** The name is written: picked, Enter, or the field left. */
  commit: []
}>()

const uid = useId()
const list = ref<HTMLElement | null>(null)
const asked = ref(false)
/** Typed since the list opened: only then is it narrowed. */
const typed = ref(false)
/** By name: the signals held change while the list is open. */
const active = ref<string | null>(null)

const shown = computed(() => suggestedNames(props.names, typed.value ? props.modelValue : ''))
const open = computed(() => asked.value && shown.value.length > 0)
const at = computed(() => shown.value.findIndex((s) => s.name === active.value))

function reveal(): void {
  if (!asked.value) typed.value = false
  asked.value = true
  void nextTick(() => list.value?.scrollIntoView({ block: 'nearest' }))
}

function close(): void {
  asked.value = false
  active.value = null
}

function onInput(e: Event): void {
  reveal()
  typed.value = true
  active.value = null
  emit('update:modelValue', (e.target as HTMLInputElement).value)
}

function pick(name: string): void {
  close()
  emit('update:modelValue', name)
  emit('commit')
}

function onKeyDown(e: KeyboardEvent): void {
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    reveal()
    active.value = shown.value[step(at.value, shown.value.length, e.key)]?.name ?? null
    void nextTick(() =>
      list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }),
    )
  } else if (e.key === 'Enter') {
    // Picks without sending the form around it; a name typed is sent as usual.
    if (open.value && at.value >= 0) {
      e.preventDefault()
      pick(shown.value[at.value].name)
    } else close()
  } else if (e.key === 'Escape' && open.value) {
    e.preventDefault()
    e.stopPropagation()
    close()
  }
}
</script>

<template>
  <span class="name-field">
    <input
      :id="id"
      class="mono"
      type="text"
      role="combobox"
      spellcheck="false"
      autocomplete="off"
      aria-autocomplete="list"
      :aria-expanded="open"
      :aria-controls="open ? `${uid}-list` : undefined"
      :aria-activedescendant="open && at >= 0 ? `${uid}-${at}` : undefined"
      :aria-label="label"
      :aria-invalid="invalid"
      :placeholder="placeholder"
      :disabled="disabled"
      :value="modelValue"
      @click="reveal"
      @input="onInput"
      @change="emit('commit')"
      @keydown="onKeyDown"
      @blur="close"
    />
    <!-- The press is held back so that the field keeps the focus: losing it closes the list. -->
    <span
      v-if="open"
      :id="`${uid}-list`"
      ref="list"
      class="list"
      role="listbox"
      :aria-label="t('settings.signals.title')"
      @mousedown.prevent
    >
      <span
        v-for="(s, i) in shown"
        :id="`${uid}-${i}`"
        :key="s.name"
        class="option"
        role="option"
        :aria-selected="i === at"
        @click="pick(s.name)"
      >
        <span class="mono">{{ s.name }}</span>
        <span v-if="s.value !== undefined" class="value">{{ s.value }}</span>
      </span>
    </span>
  </span>
</template>

<style scoped>
.name-field {
  position: relative;
  display: inline-block;
}

input {
  width: 100%;
  padding: var(--field-pad, 4px) var(--gap-2);
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--field-radius, var(--r-sm));
  color: var(--text);
  font-size: var(--field-size, 12px);
}

input[aria-invalid='true'] {
  border-color: var(--bad);
}

input:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.list {
  position: absolute;
  z-index: 10;
  top: calc(100% + 2px);
  left: 0;
  min-width: 100%;
  max-width: 24em;
  max-height: 168px;
  overflow-y: auto;
  padding: var(--gap-1) 0;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  box-shadow: var(--shadow);
}

.option {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--gap-3);
  padding: 5px var(--gap-2);
  color: var(--text);
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.option:hover,
.option[aria-selected='true'] {
  background: var(--raised-2);
}

/* What a sender wrote, up to 256 characters: one line of it is enough to tell. */
.value {
  overflow: hidden;
  min-width: 0;
  color: var(--text-muted);
  text-overflow: ellipsis;
}
</style>
