<script setup lang="ts">
/**
 * The Activity tab: what changed the lighting last, and why (#427). It answers
 * "why is my keyboard showing this".
 *
 * Kept in memory by Rust, the newest first, and forgotten when Candeo quits.
 * No slider being moved, no setting following a signal, no preview: what is
 * listed is what someone or a rule did.
 */
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { useRouter } from 'vue-router'

import { getSettings, listActivity, onActivityChanged, type ActivityLine } from '../api/candeo'
import { effectName } from '../api/effectKey'
import { message } from '../api/journal'
import FailureNote from '../components/FailureNote.vue'
import { causeText, changeText, ruleToOpen, whenText } from '../composables/activity'
import { named } from '../composables/useEffects'
import { languageTag, t } from '../i18n'
import { localized } from '../i18n/text'

const router = useRouter()

const lines = ref<ActivityLine[] | null>(null)
/** Read with the lines: those that can still be opened. */
const rules = ref<unknown[]>([])
/** Read with the lines: which of them are today's. */
const now = ref(Date.now())
const problem = ref<string | null>(null)

let unlisten: UnlistenFn | null = null
let gone = false
let asked = 0

async function load(): Promise<void> {
  const mine = ++asked
  try {
    const [read, settings] = await Promise.all([listActivity(), getSettings().catch(() => null)])
    // Two changes ask twice, and the first answer may come last.
    if (mine !== asked) return
    lines.value = read
    // Unread settings open nothing, and the changes are still listed.
    rules.value = settings?.rules ?? []
    now.value = Date.now()
    problem.value = null
  } catch (e) {
    if (mine === asked) problem.value = message(e)
  }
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

/** Its key names it, deleted since or not. */
function nameOf(key: string): string {
  return key.startsWith('hardware:') ? named(key).name : effectName(key)
}

function openRule(rule: string): void {
  void router.push({ name: 'automations', query: { rule } })
}

function place(line: ActivityLine): string {
  return line.region === undefined
    ? line.device
    : t('effects.regionOfDevice', { device: line.device, region: localized(line.region) })
}
</script>

<template>
  <section class="page">
    <header>
      <h1>{{ t('activity.title') }}</h1>
      <p class="lead">{{ t('activity.lead') }}</p>
    </header>

    <FailureNote v-if="problem" @close="problem = null">{{ problem }}</FailureNote>
    <table v-if="lines?.length" data-tour="activity">
      <thead>
        <tr>
          <th scope="col">{{ t('activity.when') }}</th>
          <th scope="col">{{ t('activity.device') }}</th>
          <th scope="col">{{ t('activity.change') }}</th>
          <th scope="col">{{ t('activity.cause') }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="line in lines" :key="line.id">
          <td class="when">{{ whenText(line.at, now, languageTag()) }}</td>
          <td>{{ place(line) }}</td>
          <td class="change">{{ changeText(line.change, nameOf) }}</td>
          <td class="cause">
            <button
              v-if="ruleToOpen(line.cause, rules)"
              type="button"
              class="link"
              @click="openRule(ruleToOpen(line.cause, rules)!)"
            >
              {{ causeText(line.cause, nameOf) }}
            </button>
            <template v-else>{{ causeText(line.cause, nameOf) }}</template>
          </td>
        </tr>
      </tbody>
    </table>
    <p v-else-if="lines" class="none" data-tour="activity">{{ t('activity.empty') }}</p>
  </section>
</template>

<style scoped>
.page {
  display: flex;
  flex-direction: column;
  gap: var(--gap-4);
  padding: var(--gap-4);
  max-width: 1280px;
}

h1 {
  margin: 0;
}

.lead {
  margin: 4px 0 0;
  color: var(--text-muted);
  font-size: 13px;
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

.link {
  padding: 0;
  color: var(--accent);
  text-align: left;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.none {
  margin: 0;
  color: var(--text-muted);
  font-size: 13px;
}
</style>
