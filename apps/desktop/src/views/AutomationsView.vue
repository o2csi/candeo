<script setup lang="ts">
/**
 * Automations: rules that interrupt the effect applied on a device for a while,
 * then give it back (#106, `docs/design/inputs-and-automations.md` §3.5).
 *
 * Each rule reads as a sentence of chips — *every hour on weekdays, on
 * DeathStalker V2 Pro, show Clock for 10 s* — and every chip opens what changes
 * it. When is a cron expression: the chips write the common ones, and the
 * advanced field takes any, with the format explained beside it. One of the two
 * holds the rule at a time; the other is shown disabled. Or when is "after 10 min
 * idle" (#179), which lasts until someone is back: no days, no duration. Or when
 * is a signal equal to a value (#108), shown while it holds or flashed for a
 * duration at each receipt. Or when an application is in front (#476), for as
 * long as it stays there.
 *
 * Rules are saved as soon as a gesture ends: there is no Save button to forget,
 * and the scheduler, in Rust, sees the change within a second, window closed or
 * not. Their order is their priority, changed by dragging a rule, or with its
 * arrows from the keyboard.
 */
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { useRoute, useRouter } from 'vue-router'

import {
  getLayout,
  getSettings,
  getSignalsApi,
  frontAvailable,
  idleAvailable,
  keysAvailable,
  listDevices,
  listEffects,
  listSignals,
  onSignalsChanged,
  onStateChanged,
  setAutomationsPaused,
  setRules,
  tryRule,
  type Bindings,
  type EffectEntry,
  type HeldSignal,
  type Rule,
  type SignalTrigger,
} from '../api/candeo'
import { message } from '../api/journal'
import type { DeviceInfo, DeviceRef, LayoutInfo } from '../api/types'
import DaysChip from '../components/DaysChip.vue'
import DevicesChip from '../components/DevicesChip.vue'
import DurationChip from '../components/DurationChip.vue'
import FailureNote from '../components/FailureNote.vue'
import FrequencyChip from '../components/FrequencyChip.vue'
import PlaceChip from '../components/PlaceChip.vue'
import ReorderControls from '../components/ReorderControls.vue'
import RuleSettings from '../components/RuleSettings.vue'
import { applies, listedDevices, offeredFor, wants } from '../composables/applies'
import { declaredBindings, ruleReadsSignal } from '../composables/bindings'
import { useBoards } from '../composables/boards'
import { setOnItsCard, valveGames } from '../composables/games'
import { withKeys, withPlace, withRuleLook } from '../composables/place'
import { hardwareEffectsFor, hardwareEffectsForAll, named, type HardwareEffect } from '../composables/useEffects'
import {
  EVERY_DAY,
  FOR_PRESETS,
  blankRule,
  editable,
  examples,
  expression,
  flashedFor,
  holds,
  lastingUntilPressed,
  moved,
  offersPress,
  readSimple,
  ruleEffect,
  switchedOn,
  untilPressed,
  whileItHolds,
  withRuleEffect,
  withTrigger,
  writeSimple,
  type Days,
  type Frequency,
  type Simple,
} from '../composables/rules'
import { joinNames, t } from '../i18n'

const router = useRouter()
const route = useRoute()
const { readBoards, boardsOf } = useBoards()

/** The rules as the file holds them: a hand-edited one may not be a `Rule`. */
const rules = ref<unknown[]>([])
const paused = ref(false)
const library = ref<EffectEntry[]>([])
const devices = ref<DeviceInfo[]>([])
/**
 * Each adopted device's layout, keyed "vid:pid".
 *
 * It says which effects its firmware runs: a rule's sentence must not offer a
 * mode the device would refuse.
 */
const layouts = reactive<Record<string, LayoutInfo>>({})
const problem = ref<string | null>(null)
const loaded = ref(false)
/** Whether this system says how long the computer has been idle. */
const idleHere = ref(false)
/** Whether this system says which application is in front. */
const frontHere = ref(false)
/** Whether this system reads key presses. */
const keysHere = ref(false)
/** The signals held now: their names are suggested to a signal rule. */
const held = ref<HeldSignal[]>([])
/**
 * Whether Candeo receives signals. Assumed until read, so that no rule is said
 * to wait in vain before anyone knows.
 */
const receiving = ref(true)

/**
 * Which rules someone switched to the advanced field, or back. Unset, a rule
 * opens where its expression can be shown: chips when they can say it.
 */
const advancedChosen = reactive<Record<string, boolean>>({})

let unlisten: UnlistenFn | null = null
let unlistenSignals: UnlistenFn | null = null
let gone = false

/**
 * What the signals add to the tab: suggestions and a warning. Neither is needed
 * to edit a rule, so neither failing stops the tab.
 */
async function loadSignals(): Promise<void> {
  const [api, now] = await Promise.all([
    getSignalsApi().catch(() => null),
    listSignals().catch(() => [] as HeldSignal[]),
  ])
  receiving.value = api?.enabled ?? true
  held.value = now
}

async function load(): Promise<void> {
  try {
    const [settings, effects, found, idle, keys, front] = await Promise.all([
      getSettings(),
      listEffects(),
      listDevices(),
      idleAvailable(),
      keysAvailable(),
      frontAvailable(),
    ])
    rules.value = settings.rules
    paused.value = settings.preferences.automationsPaused ?? false
    library.value = effects
    devices.value = found.filter((d) => d.state === 'adopted')
    idleHere.value = idle
    keysHere.value = keys
    frontHere.value = front
    // A layout that cannot be read is not a failure here: the whole catalogue is
    // then offered, as it was before a device said what it runs.
    for (const d of devices.value) {
      const known = await getLayout({ vid: d.vid, pid: d.pid }).catch(() => null)
      if (known) layouts[deviceKey(d)] = known
    }
  } catch (e) {
    problem.value = message(e)
  } finally {
    loaded.value = true
  }
}

/** The rule someone came for from *Activity* (#543), marked until they go on. */
const asked = ref<string | null>(null)
const list = ref<HTMLElement | null>(null)

function isAsked(rule: unknown): boolean {
  return asked.value !== null && editable(rule) && rule.id === asked.value
}

async function showAsked(): Promise<void> {
  const id = route.query.rule
  const at = rules.value.findIndex((rule) => editable(rule) && rule.id === id)
  if (typeof id !== 'string' || at < 0) return
  asked.value = id
  await nextTick()
  const row = list.value?.children[at]
  if (!(row instanceof HTMLElement)) return
  row.scrollIntoView({ block: 'center' })
  row.focus({ preventScroll: true })
}

onMounted(async () => {
  await Promise.all([load(), loadSignals()])
  if (!gone) await showAsked()
  // The tray pauses automations too: what this screen shows follows.
  if (gone) return
  const stop = await onStateChanged(() => void Promise.all([load(), loadSignals()])).catch(
    () => null,
  )
  // Left while it was subscribing: nobody would unsubscribe.
  if (gone) return stop?.()
  unlisten = stop
  const stopSignals = await onSignalsChanged(() => void loadSignals()).catch(() => null)
  if (gone) return stopSignals?.()
  unlistenSignals = stopSignals
})

onBeforeUnmount(() => {
  gone = true
  unlisten?.()
  unlistenSignals?.()
})

// ---------------------------------------------------------------- saving

/** Writes the rules, and shows the list as it will be before the answer. */
async function save(next: unknown[]): Promise<void> {
  problem.value = null
  const before = rules.value
  rules.value = next
  try {
    await setRules(next as Rule[])
  } catch (e) {
    // Refused — an expression that is not cron, most often: the list goes back to
    // what the file holds, and the field shows it again.
    rules.value = before
    problem.value = message(e)
  }
}

/** A copy that holds none of the reactive proxy: what goes to Rust is plain JSON. */
function plain(rule: Rule): Rule {
  return JSON.parse(JSON.stringify(rule)) as Rule
}

function update(index: number, change: (rule: Rule) => Rule): void {
  const current = rules.value[index]
  if (!editable(current)) return
  const copy = plain(current)
  const changed = change(copy)
  // Chosen again, what a rule has already writes nothing.
  if (changed !== copy) void save(rules.value.map((r, i) => (i === index ? changed : r)))
}

function remove(index: number): void {
  void save(rules.value.filter((_, i) => i !== index))
}

function move(from: number, to: number): void {
  void save(moved(rules.value, from, to))
}

async function pause(event: Event): Promise<void> {
  const on = (event.target as HTMLInputElement).checked
  problem.value = null
  try {
    await setAutomationsPaused(on)
    paused.value = on
  } catch (e) {
    problem.value = message(e)
  }
}

async function attempt(rule: Rule): Promise<void> {
  problem.value = null
  try {
    await tryRule(rule.id)
  } catch (e) {
    problem.value = message(e)
  }
}

// ---------------------------------------------------------------- new rules

const firstDevice = computed(() =>
  devices.value.length ? { vid: devices.value[0].vid, pid: devices.value[0].pid } : null,
)

function addRule(): void {
  void save([...rules.value, blankRule(firstDevice.value, 'shipped:Clock')])
}

function addExamples(): void {
  const names = {
    hourly: t('automations.hourlyClock'),
    night: t('automations.nightOff'),
    away: t('automations.awayOff'),
  }
  void save([...rules.value, ...examples(firstDevice.value, names, idleHere.value)])
}

// ---------------------------------------------------------------- when

/**
 * What the chips show for a rule: its expression, or the default they start from
 * — which is also what an idle or a signal rule becomes when a time is chosen
 * instead.
 */
function simple(rule: Rule): Simple {
  return readSimple(expression(rule) ?? '') ?? { frequency: { kind: 'hour' }, days: [...EVERY_DAY] }
}

function advanced(rule: Rule): boolean {
  const expr = expression(rule)
  return expr !== null && (advancedChosen[rule.id] ?? readSimple(expr) === null)
}

function chooseFrequency(index: number, rule: Rule, frequency: Frequency): void {
  const expr = writeSimple({ frequency, days: simple(rule).days })
  update(index, (r) => withTrigger(r, { kind: 'cron', expr }))
}

function chooseIdle(index: number, rule: Rule, minutes: number): void {
  // Back to a time later, the rule opens in the chips, not in an old advanced field.
  delete advancedChosen[rule.id]
  update(index, (r) => withTrigger(r, { kind: 'idle', minutes }))
}

function chooseSignal(index: number, rule: Rule, trigger: SignalTrigger): void {
  // Back to a time later, the rule opens in the chips, not in an old advanced field.
  delete advancedChosen[rule.id]
  update(index, (r) => withTrigger(r, trigger))
}

function chooseApp(index: number, rule: Rule, name: string): void {
  // Back to a time later, the rule opens in the chips, not in an old advanced field.
  delete advancedChosen[rule.id]
  update(index, (r) => withTrigger(r, { kind: 'app', name }))
}

function chooseDays(index: number, rule: Rule, days: Days): void {
  const expr = writeSimple({ frequency: simple(rule).frequency, days })
  update(index, (r) => withTrigger(r, { kind: 'cron', expr }))
}

/**
 * Switches a rule between the chips and the advanced field. Back to the chips, an
 * expression they cannot say becomes what they start from — every hour — rather
 * than chips pretending to show something else.
 */
function chooseAdvanced(index: number, rule: Rule, event: Event): void {
  const on = (event.target as HTMLInputElement).checked
  advancedChosen[rule.id] = on
  if (!on && readSimple(expression(rule) ?? '') === null) {
    const expr = writeSimple(simple(rule))
    update(index, (r) => withTrigger(r, { kind: 'cron', expr }))
  }
}

function typeExpression(index: number, event: Event): void {
  const expr = (event.target as HTMLInputElement).value.trim()
  update(index, (r) => withTrigger(r, { kind: 'cron', expr }))
}

// ---------------------------------------------------------------- what and where

const deviceKey = (d: { vid: number; pid: number }) => `${d.vid}:${d.pid}`

function chooseDevices(index: number, devices: DeviceRef[]): void {
  update(index, (r) => ({ ...r, devices }))
}

function chooseEffect(index: number, event: Event): void {
  const effect = (event.target as HTMLSelectElement).value
  // Another effect's settings mean nothing to this one.
  update(index, (r) => withRuleEffect(r, () => ({ effect, params: {} })))
}

const builtins = computed(() => library.value.filter((e) => e.kind === 'builtin'))
const yours = computed(() => library.value.filter((e) => e.kind === 'user'))

function manifest(rule: Rule): EffectEntry | undefined {
  return library.value.find((e) => e.id === ruleEffect(rule).effect)
}

/** An effect the rule names that is neither firmware nor in the library any more. */
function missing(rule: Rule): boolean {
  return !ruleEffect(rule).effect.startsWith('hardware:') && manifest(rule) === undefined
}

function effectLabel(rule: Rule): string {
  if (ruleEffect(rule).effect.startsWith('hardware:')) return named(ruleEffect(rule).effect).name
  return manifest(rule)?.name ?? ruleEffect(rule).effect
}

/**
 * The library effects offered for a rule: those that apply to each of its
 * devices, as the gallery offers them (#288), and the one it shows.
 */
function offered(rule: Rule, list: readonly EffectEntry[]): EffectEntry[] {
  const known = rule.devices.map((d) => layouts[deviceKey(d)]).filter((l) => l !== undefined)
  return offeredFor(list, known, ruleEffect(rule).effect)
}

/** Its firmware effects: a mode one of its devices does not know is not offered. */
function hardwareFor(rule: Rule): readonly HardwareEffect[] {
  return hardwareEffectsForAll(
    rule.devices.map((d) => layouts[deviceKey(d)]),
    ruleEffect(rule).effect,
  )
}

/** The devices offered for a rule: the controlled ones its effect goes to, as its game's card does. */
function devicesOffered(rule: Rule): DeviceInfo[] {
  const { effect } = ruleEffect(rule)
  if (effect.startsWith('hardware:')) {
    return devices.value.filter((d) => hardwareEffectsFor(layouts[deviceKey(d)]).some((e) => e.id === effect))
  }
  const entry = manifest(rule)
  return entry ? devices.value.filter((d) => applies(wants(entry), d)) : devices.value
}

function hasSettings(rule: Rule): boolean {
  return Object.keys(manifest(rule)?.params ?? {}).length > 0
}

/** The rule's settings reading a signal, among those its effect still declares. */
function bindings(rule: Rule): Bindings {
  return declaredBindings(manifest(rule)?.params ?? {}, ruleEffect(rule).bindings ?? {})
}

/**
 * Whether the rule's effect, devices, place and settings are set on its game's
 * card: here it says them, and keeps its order, its trigger and its name.
 */
function onCard(rule: Rule): boolean {
  return valveGames.value && setOnItsCard(rules.value, rule)
}

/** Whether a rule may last until a press here. */
function pressOffered(rule: Rule): boolean {
  return keysHere.value && offersPress(rule, boardsOf(rule.devices))
}

function devicesText(rule: Rule): string {
  return joinNames(listedDevices([], rule.devices, boardsOf(rule.devices)).map((d) => d.name))
}

// The places are drawn on each keyboard of a rule, controlled now or not.
watch(rules, (now) => void readBoards(now.filter(editable).flatMap((r) => r.devices)))

// ---------------------------------------------------------------- dragging

const dragging = ref<number | null>(null)

function onDrop(to: number): void {
  if (dragging.value !== null) move(dragging.value, to)
  dragging.value = null
}
</script>

<template>
  <section class="page">
    <header class="head">
      <div>
        <h1>{{ t('automations.title') }}</h1>
        <p class="lead">{{ t('automations.lead') }}</p>
      </div>
      <label class="pause">
        <input type="checkbox" :checked="paused" @change="pause" />
        {{ t('automations.pause') }}
      </label>
    </header>

    <FailureNote v-if="problem" class="err" @close="problem = null">{{ problem }}</FailureNote>
    <p v-if="loaded && !devices.length" class="warn">{{ t('automations.noDevice') }}</p>

    <ol v-if="rules.length" ref="list" class="list">
      <li
        v-for="(raw, index) in rules"
        :key="editable(raw) ? raw.id : index"
        class="rule"
        data-tour="rule"
        :class="{ off: editable(raw) && !switchedOn(raw), asked: isAsked(raw) }"
        :tabindex="isAsked(raw) ? -1 : undefined"
        @focusout="asked = null"
        @dragover.prevent
        @drop="onDrop(index)"
      >
        <template v-if="editable(raw)">
          <div class="line">
            <div class="sentence">
            <input
              type="checkbox"
              class="switch"
              :checked="switchedOn(raw)"
              :disabled="raw.game !== undefined"
              :title="raw.game !== undefined ? t('automations.gameRule') : undefined"
              :aria-label="t('automations.enabled')"
              @change="update(index, (r) => ({ ...r, enabled: !r.enabled }))"
            />

            <!--
              The advanced field holds the rule. When the chips could say its
              expression they show it, disabled; when they could not, they would
              show something the rule does not do — one inert chip says where
              "when" is written instead.
            -->
            <span
              v-if="advanced(raw) && readSimple(expression(raw) ?? '') === null"
              class="by-expression"
            >
              {{ t('automations.byExpression') }}
            </span>
            <template v-else>
              <FrequencyChip
                :frequency="simple(raw).frequency"
                :disabled="advanced(raw)"
                :idle="raw.when.kind === 'idle' ? raw.when.minutes : null"
                :idle-available="idleHere"
                :signal="raw.when.kind === 'signal' ? raw.when : null"
                :signals="held"
                @change="(f) => chooseFrequency(index, raw, f)"
                @idle="(m) => chooseIdle(index, raw, m)"
                :app="raw.when.kind === 'app' ? raw.when.name : null"
                :app-available="frontHere"
                @signal="(s) => chooseSignal(index, raw, s)"
                @app="(name) => chooseApp(index, raw, name)"
              />
              <DaysChip
                v-if="raw.when.kind === 'cron'"
                :days="simple(raw).days"
                :disabled="advanced(raw)"
                @change="(d) => chooseDays(index, raw, d)"
              />
            </template>

            <span class="word">{{ t('automations.on') }}</span>
            <template v-if="onCard(raw)">
              <span>{{ devicesText(raw) }}</span>
              <span class="word">{{ t('automations.show') }}</span>
              <span>{{ effectLabel(raw) }}</span>
            </template>
            <template v-else>
              <DevicesChip
                :devices="devicesOffered(raw)"
                :chosen="raw.devices"
                :known="boardsOf(raw.devices)"
                @change="(chosen) => chooseDevices(index, chosen)"
              />

              <span class="word">{{ t('automations.show') }}</span>
              <select
                class="pick"
                :aria-label="t('automations.show')"
                :value="ruleEffect(raw).effect"
                @change="chooseEffect(index, $event)"
              >
                <optgroup :label="t('automations.hardware')">
                  <option v-for="h in hardwareFor(raw)" :key="h.id" :value="h.id">
                    {{ h.name }}
                  </option>
                </optgroup>
                <optgroup :label="t('automations.builtin')">
                  <option v-for="e in offered(raw, builtins)" :key="e.id" :value="e.id">
                    {{ e.name }}
                  </option>
                </optgroup>
                <optgroup v-if="offered(raw, yours).length" :label="t('automations.user')">
                  <option v-for="e in offered(raw, yours)" :key="e.id" :value="e.id">
                    {{ e.name }}
                  </option>
                </optgroup>
                <option v-if="missing(raw)" :value="ruleEffect(raw).effect">{{ ruleEffect(raw).effect }}</option>
              </select>
              <PlaceChip
                :rule="raw"
                :boards="boardsOf(raw.devices)"
                @place="(place) => update(index, (r) => withPlace(r, place))"
                @keys="(keys) => update(index, (r) => withKeys(r, keys))"
                @blend="(blend) => update(index, (r) => withRuleLook(r, { blend }))"
                @opacity="(opacity) => update(index, (r) => withRuleLook(r, { opacity }))"
              />
            </template>

            <template v-if="raw.when.kind === 'cron'">
              <span v-if="!untilPressed(raw)" class="word">{{ t('automations.for') }}</span>
              <DurationChip
                :seconds="raw.for?.seconds ?? 10"
                :presets="FOR_PRESETS"
                :label="t('automations.for')"
                :pressable="pressOffered(raw)"
                :pressing="untilPressed(raw)"
                @change="(s) => update(index, (r) => ({ ...r, for: { seconds: s } }))"
                @press="update(index, lastingUntilPressed)"
              />
            </template>
            <template v-else-if="raw.when.kind === 'signal'">
              <span v-if="!holds(raw.when) && !untilPressed(raw)" class="word">{{ t('automations.for') }}</span>
              <DurationChip
                :seconds="raw.for?.seconds ?? 10"
                :presets="FOR_PRESETS"
                :label="t('automations.for')"
                holdable
                :holding="holds(raw.when)"
                :pressable="pressOffered(raw)"
                :pressing="untilPressed(raw)"
                @change="(s) => update(index, (r) => flashedFor(r, s))"
                @hold="update(index, whileItHolds)"
                @press="update(index, lastingUntilPressed)"
              />
            </template>
            <span v-else-if="raw.when.kind === 'app'" class="word">{{ t('automations.whileInFront') }}</span>
            <span v-else class="word">{{ t('automations.untilBack') }}</span>
            </div>

            <div class="actions">
            <button type="button" class="ghost" @click="attempt(raw)">
              {{ t('automations.try') }}
            </button>
            <ReorderControls
              :can-up="index > 0"
              :can-down="index < rules.length - 1"
              :up-label="t('automations.moveUp')"
              :down-label="t('automations.moveDown')"
              :drag-title="t('automations.dragHint')"
              @up="move(index, index - 1)"
              @down="move(index, index + 1)"
              @dragstart="dragging = index"
              @dragend="dragging = null"
            />
            <button type="button" class="ghost" @click="remove(index)">
              {{ t('automations.delete') }}
            </button>
            </div>
          </div>

          <div class="more">
            <div v-if="raw.when.kind === 'cron'" class="advanced">
              <label class="toggle">
                <input
                  type="checkbox"
                  :checked="advanced(raw)"
                  @change="chooseAdvanced(index, raw, $event)"
                />
                {{ t('automations.advanced') }}
              </label>
              <input
                class="expr mono"
                type="text"
                spellcheck="false"
                :aria-label="t('automations.expression')"
                :value="expression(raw) ?? ''"
                :disabled="!advanced(raw)"
                @change="typeExpression(index, $event)"
              />
            </div>
            <details v-if="advanced(raw)" class="format">
              <summary>{{ t('automations.format') }}</summary>
              <p class="help">{{ t('automations.expressionHelp') }}</p>
            </details>

            <input
              class="name"
              type="text"
              :placeholder="t('automations.name')"
              :aria-label="t('automations.name')"
              :value="raw.name"
              @change="
                update(index, (r) => ({ ...r, name: ($event.target as HTMLInputElement).value }))
              "
            />
            <button v-if="onCard(raw)" type="button" class="ghost card" @click="router.push({ name: 'games' })">
              {{ t('layers.rules.openGames') }}
            </button>
            <details v-else-if="hasSettings(raw)" class="settings">
              <summary>{{ t('automations.settingsOf', { effect: effectLabel(raw) }) }}</summary>
              <RuleSettings
                :rule="raw"
                :effect="manifest(raw)"
                :signals="held"
                :receiving="receiving"
                @change="(to) => update(index, to)"
              />
            </details>
          </div>

          <p v-if="missing(raw)" class="warn">
            {{ t('automations.missingEffect', { effect: ruleEffect(raw).effect }) }}
          </p>
          <p v-if="raw.when.kind === 'idle' && !idleHere" class="warn">
            {{ t('automations.idleRuleUnavailable') }}
          </p>
          <p v-if="raw.when.kind === 'app' && !frontHere" class="warn">
            {{ t('automations.appRuleUnavailable') }}
          </p>
          <p
            v-if="!receiving && ruleReadsSignal(raw, manifest(raw)?.readsSignals, bindings(raw))"
            class="warn"
          >
            {{ t('automations.signalsOff') }}
          </p>
        </template>

        <template v-else>
          <div class="line">
            <span class="unreadable">{{ t('automations.unreadable') }}</span>
            <span class="spacer" />
            <button type="button" class="ghost" @click="remove(index)">
              {{ t('automations.delete') }}
            </button>
          </div>
        </template>
      </li>
    </ol>

    <div v-else-if="loaded" class="empty" data-tour="rule">
      <p>{{ t('automations.empty') }}</p>
      <button type="button" class="solid" @click="addExamples">
        {{ t('automations.addExamples') }}
      </button>
    </div>

    <footer class="foot">
      <button type="button" class="ghost" data-tour="newRule" @click="addRule">{{ t('automations.newRule') }}</button>
      <p v-if="rules.length > 1" class="note">{{ t('automations.priority') }}</p>
    </footer>
  </section>
</template>

<style scoped>
.page {
  display: flex;
  flex-direction: column;
  gap: var(--gap-4);
  padding: var(--gap-4);
  /* Wide enough for a rule's sentence on one line; it wraps below that. */
  max-width: 1280px;
}

.head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--gap-3);
}

.head h1 {
  margin: 0;
}

.lead {
  margin: 4px 0 0;
  color: var(--text-muted);
  font-size: 13px;
}

.pause {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  color: var(--text-muted);
  font-size: 13px;
  white-space: nowrap;
}

.list {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  margin: 0;
  padding: 0;
  list-style: none;
}

.rule {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  padding: var(--gap-3) var(--gap-4);
  background: var(--raised);
  border: 1px solid var(--line);
  border-radius: var(--r-lg);
}

/* Where Activity led: the focus is on it. */
.rule.asked {
  outline: 2px solid var(--accent);
}

/* Switched off: kept, readable, visibly resting. */
.rule.off {
  background: none;
  border-style: dashed;
}

.line {
  display: flex;
  align-items: flex-start;
  gap: var(--gap-3);
  font-size: 14px;
}

/* The sentence wraps on a narrow window; the actions stay together, on the right. */
.sentence {
  display: flex;
  flex: 1;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--gap-2);
  min-width: 0;
}

.actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: var(--gap-2);
}

.by-expression {
  padding: 3px var(--gap-2);
  border-radius: var(--r-md);
  background: var(--raised-2);
  color: var(--text-faint);
  font-style: italic;
  white-space: nowrap;
}

.format summary {
  color: var(--text-muted);
  font-size: 12px;
  cursor: pointer;
}

.word {
  color: var(--text-muted);
}

.pick {
  padding: 3px var(--gap-2);
  border-radius: var(--r-md);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 500;
  border: none;
}

.spacer {
  flex: 1;
}

.more {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  padding-left: 44px;
}

.advanced {
  display: flex;
  align-items: center;
  gap: var(--gap-3);
}

.toggle {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  color: var(--text-muted);
  font-size: 13px;
  white-space: nowrap;
}

.expr {
  width: 16em;
  font-size: 13px;
}

.expr:disabled {
  opacity: 0.5;
}

.help {
  margin: 0;
  max-width: 70ch;
  color: var(--text-faint);
  font-size: 12px;
  white-space: pre-line;
}

.name {
  max-width: 280px;
  font-size: 13px;
}

.card {
  align-self: flex-start;
}

.settings summary {
  color: var(--text-muted);
  font-size: 13px;
  cursor: pointer;
}

.solid,
.ghost {
  padding: 5px var(--gap-3);
  border-radius: var(--r-md);
  font-size: 13px;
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

.ghost:hover:not(:disabled) {
  color: var(--text);
  background: var(--raised-2);
}

.unreadable {
  color: var(--text-faint);
  font-size: 13px;
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--gap-3);
  color: var(--text-muted);
}

.empty p {
  margin: 0;
}

.foot {
  display: flex;
  align-items: center;
  gap: var(--gap-3);
}

.note {
  margin: 0;
  color: var(--text-faint);
  font-size: 12px;
}

.err {
  margin: 0;
  padding: var(--gap-2) var(--gap-3);
  border: 1px solid var(--bad);
  border-radius: var(--r-md);
  background: color-mix(in srgb, var(--bad) 10%, transparent);
  font-size: 13px;
}

.warn {
  margin: 0;
  padding: var(--gap-2) var(--gap-3);
  border: 1px solid var(--warn);
  border-radius: var(--r-md);
  background: color-mix(in srgb, var(--warn) 10%, transparent);
  font-size: 13px;
}
</style>
