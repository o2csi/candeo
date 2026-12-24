<script setup lang="ts">
/**
 * What changed the lighting last, and why (#427): it answers "why is my keyboard
 * showing this", under the rules, which are the usual answer.
 *
 * Kept in memory by Rust, the newest first, and forgotten when Candeo quits.
 * No slider being moved, no setting following a signal, no preview: what is
 * listed is what someone or a rule did.
 */
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'

import { listActivity, onActivityChanged, type ActivityLine } from '../api/candeo'
import { causeText, changeText, whenText } from '../composables/activity'
import { currentLanguage, t } from '../i18n'
import { localized } from '../i18n/text'

defineProps<{
  /** An effect's name from its key, as the page names it elsewhere. */
  effectName: (key: string) => string
}>()

const lines = ref<ActivityLine[] | null>(null)
/** Read with the lines: which of them are today's. */
const now = ref(Date.now())

let unlisten: UnlistenFn | null = null
let gone = false
let asked = 0

async function load(): Promise<void> {
  const mine = ++asked
  // Nothing to say of a list that cannot be read: the rules above still work.
  const read = await listActivity().catch(() => null)
  // Two changes ask twice, and the first answer may come last.
  if (read === null || mine !== asked) return
  lines.value = read
  now.value = Date.now()
}

/** Past midnight, with nothing new: today's lines are yesterday's. */
const minutes = setInterval(() => (now.value = Date.now()), 60_000)

onMounted(async () => {
  const stop = await onActivityChanged(() => void load()).catch(() => null)
  // Left while it was subscribing: nobody would unsubscribe.
  if (gone) return stop?.()
  unlisten = stop
  await load()
})

onBeforeUnmount(() => {
  gone = true
  clearInterval(minutes)
  unlisten?.()
})

function place(line: ActivityLine): string {
  return line.region === undefined
    ? line.device
    : t('effects.regionOfDevice', { device: line.device, region: localized(line.region) })
}
</script>

<template>
  <section v-if="lines" class="recent" aria-labelledby="recent-changes">
    <h2 id="recent-changes">{{ t('automations.recent.title') }}</h2>
    <table v-if="lines.length">
      <thead>
        <tr>
          <th scope="col">{{ t('automations.recent.when') }}</th>
          <th scope="col">{{ t('automations.recent.device') }}</th>
          <th scope="col">{{ t('automations.recent.change') }}</th>
          <th scope="col">{{ t('automations.recent.cause') }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="line in lines" :key="line.id">
          <td class="when">{{ whenText(line.at, now, currentLanguage()) }}</td>
          <td>{{ place(line) }}</td>
          <td class="change">{{ changeText(line.change, effectName) }}</td>
          <td class="cause">{{ causeText(line.cause, effectName) }}</td>
        </tr>
      </tbody>
    </table>
    <p v-else class="none">{{ t('automations.recent.empty') }}</p>
  </section>
</template>

<style scoped>
.recent {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  margin-top: var(--gap-4);
}

h2 {
  margin: 0;
  font-size: 15px;
}

table {
  border-collapse: collapse;
  font-size: 13px;
}

th,
td {
  padding: var(--gap-1) var(--gap-4) var(--gap-1) 0;
  border-bottom: 1px solid var(--line);
  text-align: left;
  vertical-align: baseline;
  overflow-wrap: anywhere;
}

th {
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 500;
}

/* Digits of one width, so the times line up. */
.when {
  color: var(--text-muted);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.change {
  font-weight: 500;
}

.cause {
  color: var(--text-muted);
}

.none {
  margin: 0;
  color: var(--text-muted);
  font-size: 13px;
}
</style>
