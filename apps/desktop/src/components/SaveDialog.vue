<script setup lang="ts">
/**
 * Saving a layer or a mask, and renaming either (`docs/design/layers-ui.md`
 * §5.2, §5.4): a name, and *What is saved*, a list with a check per line, so
 * that nobody has to guess whether the blend goes with it.
 *
 * A modal `dialog` named by its title (§8, 2.4.3, 2.1.2): `showModal` keeps
 * the focus inside and makes the rest inert; the name takes the focus,
 * selected; Enter saves, Escape cancels; closing gives the focus back to the
 * button that opened it.
 *
 * The parent hands the command as a function: a name Rust refuses is said
 * under the field, which keeps what was typed.
 */
import { computed, nextTick, ref, useId, watch } from 'vue'

import { message } from '../api/journal'
import type { KeyInfo, OutlinePart } from '../api/types'
import { SAVED_NAME_MAX, savedName, type SavedItem } from '../composables/layers'
import { t } from '../i18n'
import RegionGlyph from './RegionGlyph.vue'

const props = defineProps<{
  open: boolean
  title: string
  /** The name proposed, selected so that typing replaces it. */
  name: string
  /** The name stays: only what is saved under it changes. */
  fixed?: boolean
  /** *What is saved*; empty for a rename. */
  items: readonly SavedItem[]
  /** The target's layout, for an item drawn on it. */
  layout: { keys: readonly KeyInfo[]; outline?: readonly OutlinePart[] } | null
  /** Before the list, a paragraph each: why a file is refused. */
  said?: readonly string[]
  /** Under the list: where it will appear. */
  note?: string
  /** *Save*, or *Rename*. */
  confirm: string
  /** *Cancel*, unless there is nothing to cancel. */
  cancel?: string
  /** Whether a name is taken, ignoring case: said before Rust is asked. */
  taken: (name: string) => boolean
  submit: (name: string) => Promise<void>
}>()

const emit = defineEmits<{
  close: []
}>()

const uid = useId()
const dialog = ref<HTMLDialogElement | null>(null)
const field = ref<HTMLInputElement | null>(null)
const submitButton = ref<HTMLButtonElement | null>(null)
const draft = ref('')
const busy = ref(false)
const problem = ref<string | null>(null)

/** Where the focus was when the dialog opened: it goes back there. */
let opener: HTMLElement | null = null

const clash = computed(() => props.taken(draft.value))
/** A fixed name is the caller's: only one typed here is judged. */
const unusable = computed(() => !props.fixed && (savedName(draft.value) === '' || clash.value))
const refused = computed(() => (clash.value ? t('layers.save.taken') : problem.value))

watch(
  () => props.open,
  async (open) => {
    if (open) {
      draft.value = props.name
      problem.value = null
      // After the tick: a menu that opened the dialog gives the focus back to
      // its button first, and that button is where it must come back.
      await nextTick()
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
      if (!dialog.value?.open) dialog.value?.showModal()
      if (props.fixed) submitButton.value?.focus()
      field.value?.focus()
      field.value?.select()
    } else if (dialog.value?.open) {
      dialog.value.close()
    }
  },
  { immediate: true },
)

/** Closes, whatever asked: the button, Escape, a save done. */
function close(): void {
  if (dialog.value?.open) dialog.value.close()
  emit('close')
  const back = opener
  opener = null
  void nextTick(() => back?.focus())
}

/** Escape: the dialog's own `cancel`, turned into the parent's state. */
function onCancel(e: Event): void {
  e.preventDefault()
  if (!busy.value) close()
}

/** While a command runs, Escape is stopped at the key: a browser closes a dialog on the second one, whatever `cancel` said. */
function onEscape(e: KeyboardEvent): void {
  if (busy.value) e.preventDefault()
}

async function onSubmit(): Promise<void> {
  if (unusable.value || busy.value) return
  busy.value = true
  problem.value = null
  try {
    await props.submit(props.fixed ? props.name : savedName(draft.value))
    close()
  } catch (e) {
    problem.value = message(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <dialog ref="dialog" class="dialog" :aria-labelledby="`${uid}-title`" :aria-describedby="said ? `${uid}-said` : undefined" @cancel="onCancel" @keydown.esc="onEscape">
    <form class="body" @submit.prevent="onSubmit">
      <h2 :id="`${uid}-title`">{{ title }}</h2>

      <div v-if="said" :id="`${uid}-said`" class="said">
        <p v-for="line in said" :key="line">{{ line }}</p>
      </div>

      <label v-if="!fixed" class="name">
        <span>{{ t('layers.save.name') }}</span>
        <input
          ref="field"
          v-model="draft"
          type="text"
          spellcheck="false"
          autocomplete="off"
          :maxlength="SAVED_NAME_MAX"
          :aria-invalid="refused !== null"
          :aria-describedby="refused ? `${uid}-refused` : undefined"
        />
      </label>
      <p v-if="refused" :id="`${uid}-refused`" class="refused" role="alert">{{ refused }}</p>

      <div v-if="items.length" class="saved">
        <p :id="`${uid}-list`" class="list-title">{{ t('layers.save.whatIsSaved') }}</p>
        <ul class="list" :aria-labelledby="`${uid}-list`">
          <li v-for="(item, n) in items" :key="item.label" class="item" :class="{ drawn: item.lit }">
            <svg v-if="item.left" class="cross" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
              <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />
            </svg>
            <svg v-else class="tick" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M2 6.5 4.8 9 10 3" />
            </svg>
            <span class="key">{{ item.label }}</span>
            <span class="value">
              <RegionGlyph v-if="item.lit" size="tile" :layout="layout" :positions="item.lit" />
              <span :class="{ 'sr-only': item.lit }">{{ item.value }}</span>
              <span v-if="item.note" class="sub">{{ item.note }}</span>
              <template v-if="item.choice">
                <span :id="`${uid}-wrong-${n}`" class="wrong">
                  <span v-for="line in item.choice.wrong" :key="line" class="sub">{{ line }}</span>
                </span>
                <span class="choices" role="radiogroup" :aria-label="item.label" :aria-describedby="`${uid}-wrong-${n}`">
                  <label class="choice">
                    <input class="sr-only" type="radio" :name="`${uid}-choice-${n}`" :checked="!item.choice.out" :disabled="busy" @change="item.choice.choose(false)" />
                    <svg class="tick" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M2 6.5 4.8 9 10 3" />
                  </svg>
                    <span class="fixes">
                      <span v-for="line in item.choice.fix" :key="line">{{ line }}</span>
                    </span>
                  </label>
                  <label class="choice">
                    <input class="sr-only" type="radio" :name="`${uid}-choice-${n}`" :checked="item.choice.out" :disabled="busy" @change="item.choice.choose(true)" />
                    <svg class="bad" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
                    <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />
                  </svg>
                    <span>{{ item.choice.leave }}</span>
                  </label>
                </span>
              </template>
            </span>
          </li>
        </ul>
      </div>

      <p v-if="note" class="note">{{ note }}</p>

      <div class="buttons">
        <button type="button" class="ghost" :disabled="busy" @click="close">
          {{ cancel ?? t('layers.save.cancel') }}
        </button>
        <button
          ref="submitButton"
          type="submit"
          class="solid"
          :disabled="busy || unusable"
        >
          {{ confirm }}
        </button>
      </div>
    </form>
  </dialog>
</template>

<style scoped>
.dialog {
  width: 460px;
  max-width: calc(100vw - 32px);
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
  padding: var(--gap-4);
}

h2 {
  font-size: 17px;
  overflow-wrap: anywhere;
}

.name {
  display: flex;
  flex-direction: column;
  gap: 6px;
  color: var(--text-muted);
  font-size: 13px;
}

.name input {
  min-height: 34px;
  padding: 4px 10px;
  background: var(--ground);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  color: var(--text);
  font: inherit;
}

.name input[aria-invalid='true'] {
  border-color: var(--bad);
}

.refused {
  color: var(--bad);
  font-size: 12px;
}

.saved {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
}

.list-title,
.note {
  color: var(--text-muted);
  font-size: 13px;
}

.note {
  font-size: 12px;
}

.list {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  margin: 0;
  padding: 10px var(--gap-3);
  list-style: none;
  border: 1px solid var(--line);
  border-radius: var(--r-md);
}

.item {
  display: grid;
  grid-template-columns: 16px 72px minmax(0, 1fr);
  gap: var(--gap-2);
  align-items: baseline;
  font-size: 13px;
}

/* A drawing has no baseline to share with its label. */
.item.drawn {
  align-items: center;
}

.tick {
  color: var(--ok);
}

.cross {
  color: var(--warn);
}

.key {
  color: var(--text-muted);
}

.value {
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow-wrap: anywhere;
}

.sub {
  color: var(--text-muted);
  font-size: 12px;
}

.said {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  font-size: 13px;
  overflow-wrap: anywhere;
  user-select: text;
}

.choices {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  margin-top: 4px;
}

/* Around the hidden radio, so that showing it focused scrolls to the choice. */
.choice {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 28px;
  padding: 3px 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  color: var(--text-muted);
  cursor: pointer;
}

.choice:has(:checked) {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--text);
}

.choice:has(:focus-visible) {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.wrong,
.fixes {
  display: flex;
  flex-direction: column;
}

.bad {
  color: var(--bad);
}

.buttons {
  display: flex;
  justify-content: flex-end;
  gap: var(--gap-2);
}

.solid {
  min-height: 34px;
  padding: 6px 14px;
  background: var(--accent);
  border-radius: var(--r-md);
  color: var(--accent-ink);
  font-weight: 600;
}

.ghost {
  min-height: 34px;
  padding: 6px 14px;
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  color: var(--text-muted);
}

.solid:disabled,
.ghost:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
</style>
