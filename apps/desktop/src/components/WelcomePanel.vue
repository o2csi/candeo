<script setup lang="ts">
/**
 * The first screen of someone who has never controlled a device
 * (`docs/design/welcome.md`): two clicks from it, their keyboard is lit.
 *
 * It decides nothing: `welcomeStep` says what to show, and the effects screen,
 * which it stands in for, controls the device and applies the effect.
 */
import { computed, nextTick, ref, watch } from 'vue'

import type { DeviceInfo, LayoutInfo, Rgb, UnsupportedDevice } from '../api/types'
import { ids } from '../composables/devicesPage'
import type { WelcomeStep } from '../composables/welcome'
import { t } from '../i18n'
import EffectSwatch from './EffectSwatch.vue'
import FailureNote from './FailureNote.vue'
import KeyboardSimulator from './KeyboardSimulator.vue'

interface First {
  id: string
  name: string
  description: string
  swatch: string[]
  /** Said here as in the gallery: it reads key presses while it runs. */
  readsKeys: boolean
}

const props = defineProps<{
  step: WelcomeStep
  effects: readonly First[]
  /** The effect the device runs, `null` before the first. */
  applied: string | null
  /** The device receives its frames: running is not enough, a write can fail. */
  live: boolean
  layout: LayoutInfo | null
  frame: readonly Rgb[]
  busy: boolean
  /** What went wrong, as it was thrown. */
  failure: unknown
}>()

const emit = defineEmits<{
  control: [device: DeviceInfo]
  apply: [effect: string]
  report: [device: UnsupportedDevice]
  supported: []
  leave: []
}>()

const count = computed(() => ('devices' in props.step ? props.step.devices.length : 1))
const title = computed(() => t(`welcome.${props.step.kind}.title`, count.value))
const lead = computed(() => t(`welcome.${props.step.kind}.lead`, count.value))

/** Dark until the device is lit: a drawing in colours would say it is. */
const shown = computed<readonly Rgb[]>(() =>
  props.live
    ? props.frame
    : Array.from({ length: props.layout?.frameLen ?? 0 }, (): Rgb => [0, 0, 0]),
)

/**
 * The next step takes the place of the button just pressed: the focus goes to
 * its title, or it would fall back to the top of the window.
 */
const heading = ref<HTMLElement | null>(null)
watch(
  () => props.step.kind,
  (kind) => {
    if (kind === 'pick') void nextTick(() => heading.value?.focus())
  },
)
</script>

<template>
  <section class="welcome" :aria-label="t('welcome.label')">
    <div class="inner">
      <header>
        <h1 ref="heading" tabindex="-1">{{ title }}</h1>
        <p class="lead">{{ lead }}</p>
      </header>

      <FailureNote v-if="failure" class="failure" :closable="false" :failure="failure" />

      <template v-if="layout">
        <p v-if="live" class="live" role="status">
          <span class="dot" aria-hidden="true" />{{ t('layers.state.live') }}
        </p>
        <KeyboardSimulator class="sim" :layout="layout" :frame="shown" />
      </template>

      <ul v-if="step.kind === 'ready'" class="rows">
        <li v-for="d in step.devices" :key="`${d.vid}:${d.pid}`">
          <span class="name">{{ d.name }}</span>
          <button
            type="button"
            class="solid"
            :disabled="busy"
            :aria-label="t('welcome.controlDevice', { name: d.name })"
            @click="emit('control', d)"
          >
            {{ t('devices.control') }}
          </button>
        </li>
      </ul>

      <ul v-else-if="step.kind === 'untried'" class="rows">
        <li v-for="d in step.devices" :key="`${d.vid}:${d.pid}`">
          <span class="name">{{ d.name }}</span>
          <RouterLink to="/devices" class="solid">{{ t('welcome.toDevices') }}</RouterLink>
        </li>
      </ul>

      <ul v-else-if="step.kind === 'unsupported'" class="rows">
        <li v-for="u in step.devices" :key="`${u.vid}:${u.pid}`">
          <span :id="`welcome-${ids(u)}`" class="name">
            {{ u.maker ?? t('devices.unknownMaker') }} <span class="mono">{{ ids(u) }}</span>
          </span>
          <button
            type="button"
            class="solid"
            :title="t('devices.reportTitle')"
            :aria-describedby="`welcome-${ids(u)}`"
            @click="emit('report', u)"
          >
            {{ t('welcome.ask') }}
          </button>
        </li>
      </ul>

      <ul v-else-if="step.kind === 'pick'" class="effects">
        <li v-for="e in effects" :key="e.id">
          <button
            type="button"
            class="effect"
            :aria-pressed="applied === e.id"
            :disabled="busy"
            @click="emit('apply', e.id)"
          >
            <EffectSwatch :colors="e.swatch" />
            <span class="name">{{ e.name }}</span>
            <span class="what">{{ e.description }}</span>
            <span v-if="e.readsKeys" class="reads">{{ t('effects.readsKeys') }}</span>
          </button>
        </li>
      </ul>

      <footer>
        <button v-if="step.kind === 'none'" type="button" class="ghost" @click="emit('supported')">
          {{ t('welcome.supported') }}
        </button>
        <button type="button" :class="applied ? 'solid' : 'ghost'" @click="emit('leave')">
          {{ t('welcome.allEffects') }}
        </button>
      </footer>
    </div>
  </section>
</template>

<style scoped>
.welcome {
  height: 100%;
  overflow-y: auto;
}

.inner {
  display: flex;
  flex-direction: column;
  gap: var(--gap-4);
  max-width: 800px;
  margin: 0 auto;
  padding: var(--gap-5) var(--gap-4);
}

h1 {
  margin: 0 0 var(--gap-1);
  font-size: 22px;
  font-weight: 600;
}

/* Focused by the code, to say where the reading goes on: nothing to press. */
h1:focus {
  outline: none;
}

.lead,
.what {
  margin: 0;
  color: var(--text-muted);
}

.mono {
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 12px;
}

.failure {
  padding: var(--gap-3);
  border: 1px solid var(--bad);
  border-radius: var(--r-md);
  background: color-mix(in srgb, var(--bad) 10%, transparent);
  font-size: 13px;
}

.live {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  margin: 0 0 calc(-1 * var(--gap-2));
  color: var(--ok);
  font-size: 13px;
}

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: currentcolor;
}

ul {
  margin: 0;
  padding: 0;
  list-style: none;
}

.rows {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
}

.rows li {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--gap-3);
  padding: var(--gap-3);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  background: var(--raised);
}

.name {
  font-weight: 500;
}

.effects {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: var(--gap-3);
}

.effect {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  width: 100%;
  height: 100%;
  padding: var(--gap-3);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  background: var(--raised);
  text-align: left;
}

.effect :deep(.swatch) {
  align-self: flex-start;
}

.effect .what {
  font-size: 13px;
}

.effect .reads {
  color: var(--text-muted);
  font-size: 12px;
  font-style: italic;
}

.effect:hover:not(:disabled) {
  background: var(--raised-2);
}

.effect[aria-pressed='true'] {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.solid,
.ghost {
  min-height: 32px;
  padding: 6px var(--gap-3);
  border-radius: var(--r-md);
  font-size: 13px;
  text-decoration: none;
}

.solid {
  background: var(--accent);
  color: var(--accent-ink);
  font-weight: 500;
}

.ghost {
  border: 1px solid var(--line-strong);
  color: var(--text-muted);
}

.ghost:hover {
  color: var(--text);
  background: var(--raised-2);
}

footer {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
}

/* Four across, or two by two: never three and one left alone. */
@media (width < 760px) {
  .effects {
    grid-template-columns: repeat(2, 1fr);
  }
}
</style>
