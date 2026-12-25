<script setup lang="ts">
/**
 * The guide (`docs/design/welcome.md`): the first screen of someone who has never
 * controlled a device, and what *See the guide again* opens.
 *
 * It decides nothing: `welcomeStep` says what to show, and the effects screen,
 * which it stands in for, controls the device, applies the effect and adds the
 * layer.
 */
import { computed, nextTick, ref, watch } from 'vue'

import type { DeviceInfo, LayoutInfo, Rgb, UnsupportedDevice } from '../api/types'
import { ids } from '../composables/devicesPage'
import { phaseOf, type Phase, type WelcomeStep } from '../composables/welcome'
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
  /** The steps this person goes through, in order. */
  phases: readonly Phase[]
  effects: readonly First[]
  /** The effect shown, by the device or by the drawing; `null` before the first. */
  applied: string | null
  /** Shown on the drawing alone: nothing goes to a device. */
  drawn: boolean
  /** The guide's layer is over the effect. */
  layered: boolean
  /** Back at the devices from the effects: *Later* would be the drawing alone. */
  choosing: boolean
  /** There is a step to go back to. */
  back: boolean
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
  layer: []
  back: []
  next: []
  leave: []
}>()

const count = computed(() => ('devices' in props.step ? props.step.devices.length : 1))
const title = computed(() => t(`welcome.${props.step.kind}.title`, count.value))
const lead = computed(() =>
  props.step.kind === 'effect' && props.drawn
    ? t('welcome.effect.demo')
    : t(`welcome.${props.step.kind}.lead`, count.value),
)

const phase = computed(() => phaseOf(props.step))
const place = computed(() => props.phases.indexOf(phase.value) + 1)

/** The effect is chosen on the device before a layer goes over it. */
const canGoOn = computed(() => {
  if (phase.value === 'light') return !props.choosing
  return props.step.kind !== 'effect' || props.applied !== null
})
const nextLabel = computed(() => {
  if (place.value === props.phases.length) return t('welcome.done')
  if (phase.value === 'hello') return t('welcome.start')
  return phase.value === 'light' ? t('welcome.later') : t('welcome.next')
})
/** The main thing to do here is elsewhere: *Control*, or adding the layer. */
const nextIsMain = computed(
  () => phase.value === 'hello' || phase.value === 'effect' || (phase.value === 'layer' && props.layered),
)

/** Dark until the device is lit, or said to be a preview: colours would say it is. */
const shown = computed<readonly Rgb[]>(() =>
  props.live || props.drawn
    ? props.frame
    : Array.from({ length: props.layout?.frameLen ?? 0 }, (): Rgb => [0, 0, 0]),
)

/**
 * The next step takes the place of the button just pressed: the focus goes to
 * its title, or it would fall back to the top of the window.
 */
const heading = ref<HTMLElement | null>(null)
watch(phase, () => void nextTick(() => heading.value?.focus()))
</script>

<template>
  <section class="welcome" :aria-label="t('welcome.label')">
    <div class="inner">
      <div class="progress">
        <span class="bars" aria-hidden="true">
          <span v-for="n in phases.length" :key="n" class="bar" :class="{ on: n <= place }" />
        </span>
        <span>{{ t('welcome.progress', { n: place, total: phases.length }) }}</span>
      </div>

      <header>
        <h1 ref="heading" tabindex="-1">{{ title }}</h1>
        <p class="lead">{{ lead }}</p>
      </header>

      <FailureNote v-if="failure" class="failure" :closable="false" :failure="failure" />

      <template v-if="layout">
        <p v-if="drawn" class="state">{{ t('layers.state.preview') }}</p>
        <p v-else-if="live" class="state live" role="status">
          <span class="dot" aria-hidden="true" />{{ t('layers.state.live') }}
        </p>
        <KeyboardSimulator class="sim" :layout="layout" :frame="shown" />
      </template>

      <ul v-if="step.kind === 'ready'" class="rows">
        <li v-for="d in step.devices" :key="`${d.vid}:${d.pid}`">
          <span :id="`welcome-${ids(d)}`" class="name">{{ d.name }}</span>
          <button
            v-if="d.state === 'adopted'"
            type="button"
            class="ghost"
            :disabled="busy"
            :aria-describedby="`welcome-${ids(d)}`"
            @click="emit('control', d)"
          >
            {{ t('welcome.itsEffect') }}
          </button>
          <button
            v-else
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

      <ul v-else-if="step.kind === 'effect'" class="effects">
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

      <div v-else-if="step.kind === 'layer'">
        <button type="button" :class="layered ? 'ghost' : 'solid'" :disabled="busy" @click="emit('layer')">
          {{ layered ? t('welcome.layer.remove') : t('welcome.layer.add') }}
        </button>
      </div>

      <div v-if="step.kind === 'none'">
        <button type="button" class="ghost" @click="emit('supported')">{{ t('welcome.supported') }}</button>
      </div>

      <footer>
        <!-- *Finish*, once it shows, is the way out. -->
        <button v-if="place < phases.length || !canGoOn" type="button" class="quiet" @click="emit('leave')">
          {{ t('welcome.skip') }}
        </button>
        <span class="spacer" />
        <button v-if="back" type="button" class="ghost" @click="emit('back')">{{ t('welcome.back') }}</button>
        <button v-if="canGoOn" type="button" :class="nextIsMain ? 'solid' : 'ghost'" @click="emit('next')">
          {{ nextLabel }}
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

.progress {
  display: flex;
  align-items: center;
  gap: var(--gap-3);
  color: var(--text-muted);
  font-size: 13px;
}

.bars {
  display: flex;
  flex: 1;
  gap: var(--gap-1);
}

.bar {
  flex: 1;
  height: 4px;
  border-radius: 2px;
  background: var(--line-strong);
}

.bar.on {
  background: var(--accent);
}

.state {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  margin: 0 0 calc(-1 * var(--gap-2));
  color: var(--text-muted);
  font-size: 13px;
}

.state.live {
  color: var(--ok);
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
.ghost,
.quiet {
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

.quiet {
  color: var(--text-muted);
}

.quiet:hover,
.ghost:hover {
  color: var(--text);
  background: var(--raised-2);
}

footer {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  padding-top: var(--gap-3);
  border-top: 1px solid var(--line);
}

.spacer {
  flex: 1;
}

/* Four across, or two by two: never three and one left alone. */
@media (width < 760px) {
  .effects {
    grid-template-columns: repeat(2, 1fr);
  }
}
</style>
