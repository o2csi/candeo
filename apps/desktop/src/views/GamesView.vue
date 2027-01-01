<script setup lang="ts">
/**
 * Games (`docs/design/game-state-integration.md` §4): a card per game — where
 * it stands, connecting it, what it says now, and what plays during a match.
 *
 * The tab shows only once games are turned on in Settings.
 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'

import {
  connectGame,
  disconnectGame,
  getSettings,
  getSignalsApi,
  listEffects,
  listGames,
  listSignals,
  onSignalsChanged,
  setRules,
  tryRule,
  type EffectEntry,
  type GameView,
  type HeldSignal,
  type Rule,
} from '../api/candeo'
import { message } from '../api/journal'
import type { DeviceInfo, DeviceRef } from '../api/types'
import DevicesChip from '../components/DevicesChip.vue'
import FailureNote from '../components/FailureNote.vue'
import PlacePicker from '../components/PlacePicker.vue'
import RuleSettings from '../components/RuleSettings.vue'
import { applies, devicesFor, wants } from '../composables/applies'
import { useBoards } from '../composables/boards'
import {
  gameRule,
  gameSignals,
  leaveGame,
  playing,
  playingOn,
  withGameConnected,
  withGameRuleChanged,
  withNewGameRule,
  type WhilePlaying,
} from '../composables/games'
import { withKeys, withPlace, withRuleLook, type Place } from '../composables/place'
import { editable, ruleEffect } from '../composables/rules'
import { signalText } from '../composables/signals'
import { useDevice } from '../composables/useDevice'
import { named } from '../composables/useEffects'
import { t } from '../i18n'

const { devices } = useDevice()
const { readBoards, boardsOf } = useBoards()

const games = ref<GameView[]>([])
const held = ref<HeldSignal[]>([])
/** As the file holds them: one edited by hand may not be a `Rule`. */
const rules = ref<readonly unknown[]>([])
const effects = ref<EffectEntry[]>([])
const busy = ref(false)
/** Whether Candeo receives signals; assumed until read. */
const receiving = ref(true)
const problem = ref<string | null>(null)
/** The game just connected, which reads its file when it starts. */
const restart = ref<string | null>(null)
let unlisten: UnlistenFn | null = null
let gone = false

/** What *while playing* can light: the devices Candeo controls. */
const controlled = computed(() => devices.value.filter((d) => d.state === 'adopted'))

async function readSignals(): Promise<void> {
  held.value = await listSignals().catch(() => held.value)
}

async function load(): Promise<void> {
  try {
    const [found, settings, library] = await Promise.all([listGames(), getSettings(), listEffects()])
    games.value = found
    rules.value = settings.rules
    effects.value = library.filter((e) => e.state === 'ready')
    receiving.value = (await getSignalsApi().catch(() => null))?.enabled ?? true
    await readSignals()
  } catch (e) {
    problem.value = message(e)
  }
}

/** What was asked last: each starts from the rules the one before left. */
let last: Promise<void> = Promise.resolve()

function act(task: () => Promise<void>): Promise<void> {
  last = last.then(() => run(task))
  return last
}

async function run(task: () => Promise<void>): Promise<void> {
  busy.value = true
  problem.value = null
  try {
    await task()
  } catch (e) {
    problem.value = message(e)
  } finally {
    busy.value = false
  }
}

/** Saves the rules when they changed, shown as they will be before the answer. */
async function keep(next: readonly unknown[]): Promise<void> {
  const before = rules.value
  if (next === before) return
  rules.value = next
  try {
    await setRules(next as Rule[])
  } catch (e) {
    rules.value = before
    throw e
  }
}

const refs = (list: DeviceInfo[]) => list.map((d) => ({ vid: d.vid, pid: d.pid }))

/** Connecting a game is wanting its lighting during a match: its rule comes with it. */
const connect = (game: GameView) =>
  act(async () => {
    games.value = await connectGame(game.id)
    restart.value = game.name
    await makeRule(withGameConnected, game)
  })

const disconnect = (game: GameView) =>
  act(async () => {
    games.value = await leaveGame(rules.value, game.id, keep, disconnectGame)
    restart.value = null
  })

/** Where it stands, *playing* while a match sends its values. */
function stateOf(game: GameView): string {
  if (game.state === 'connected' && playing(held.value, game.id)) return t('games.state.playing')
  return t(`games.state.${game.state}`)
}

/**
 * The effects offered during a match: those made for the game first, and only
 * those that apply to a device Candeo controls, as the gallery offers them.
 */
function effectsFor(game: string): EffectEntry[] {
  const somewhere = effects.value.filter((e) => controlled.value.some((d) => applies(wants(e), d)))
  const mine = somewhere.filter((e) => e.game === game)
  return [...mine, ...somewhere.filter((e) => e.game !== game)]
}

/** What the effect named says of where it goes; `null` when it is not in the library. */
function wantsOf(effect: string) {
  const entry = effects.value.find((e) => e.id === effect)
  return entry ? wants(entry) : null
}

/**
 * The devices an effect goes to during a match: of those wanted, where it
 * applies, or every controlled one where it does. The ring around a laptop
 * does not get an effect drawn on rows of keys.
 */
function whereItGoes(effect: string, wanted: DeviceInfo[]): DeviceInfo[] {
  return devicesFor(wantsOf(effect), wanted, controlled.value)
}

/** The devices the card offers for its effect: the controlled ones where it applies. */
function offeredDevices(effect: string): DeviceInfo[] {
  const wanted = wantsOf(effect)
  return wanted ? controlled.value.filter((d) => applies(wanted, d)) : controlled.value
}

/** The game's own effect, where it applies, and the keyboards it goes to. */
async function makeRule(make: typeof withNewGameRule, game: GameView): Promise<void> {
  const effect = effectsFor(game.id)[0]?.id
  const wanted: WhilePlaying | null = effect
    ? { effect, devices: refs(whereItGoes(effect, controlled.value)) }
    : null
  await readBoards(wanted?.devices ?? [])
  const name = t('games.ruleName', { game: game.name })
  await keep(make(rules.value, game.id, name, wanted, boardsOf(wanted?.devices ?? [])))
}

/**
 * A connected game without its rule — connected with no device controlled, or
 * the rule deleted in Automations — gets it back on request.
 */
const useDuringMatch = (game: GameView) => act(() => makeRule(withNewGameRule, game))

/** Saves the game's *while playing* as changed on its card. */
function change(game: GameView, to: (rule: Rule) => Rule): Promise<void> {
  return act(() => keep(withGameRuleChanged(rules.value, game.id, to)))
}

/** Its rule, once: named in the template without asking for it at each use. */
function ruleOf(game: GameView): Rule[] {
  const rule = controlled.value.length ? gameRule(rules.value, game.id) : undefined
  return rule ? [rule] : []
}

function ruleDevices(rule: Rule): DeviceInfo[] {
  return controlled.value.filter((d) => rule.devices.some((r) => r.vid === d.vid && r.pid === d.pid))
}

function setEffect(game: GameView, effect: string): Promise<void> {
  return change(game, (r) => {
    const here = ruleDevices(r)
    // A device Candeo no longer controls stays in the rule: nobody touched it.
    const away = r.devices.filter((d) => !here.some((h) => h.vid === d.vid && h.pid === d.pid))
    return playingOn(r, { effect, devices: [...away, ...refs(whereItGoes(effect, here))] })
  })
}

function setDevices(game: GameView, devices: DeviceRef[]): Promise<void> {
  return change(game, (r) => playingOn(r, { effect: ruleEffect(r).effect, devices }))
}

/** Shows the rule for a moment, as in Automations, once what was just changed is saved. */
const attempt = (rule: Rule) => act(() => tryRule(rule.id))

function setPlace(game: GameView, place: Place): Promise<void> {
  return change(game, (r) => withPlace(r, place))
}

/** The effect a rule shows, when it has settings. */
function withSettings(rule: Rule): EffectEntry | undefined {
  const entry = effects.value.find((e) => e.id === ruleEffect(rule).effect)
  return entry && Object.keys(entry.params ?? {}).length > 0 ? entry : undefined
}

/** An effect chosen in Automations that this card does not offer, still named. */
function otherEffect(game: string, rule: Rule): { id: string; name: string } | null {
  const id = ruleEffect(rule).effect
  if (effectsFor(game).some((e) => e.id === id)) return null
  const name = id.startsWith('hardware:') ? named(id).name : (effects.value.find((e) => e.id === id)?.name ?? id)
  return { id, name }
}

// The places are drawn on each keyboard of a rule, controlled now or not.
watch(
  [rules, controlled],
  () => void readBoards([...refs(controlled.value), ...rules.value.filter(editable).flatMap((r) => r.devices)]),
  { immediate: true },
)

onMounted(async () => {
  await load()
  if (gone) return
  const stop = await onSignalsChanged(() => void readSignals())
  // Left while it was subscribing: nobody would unsubscribe.
  if (gone) return stop()
  unlisten = stop
})
onBeforeUnmount(() => {
  gone = true
  unlisten?.()
})
</script>

<template>
  <section class="page">
    <header class="head">
      <h1>{{ t('games.title') }}</h1>
      <p class="lead">{{ t('games.lead') }}</p>
    </header>

    <article v-for="game in games" :key="game.id" class="card" data-tour="game">
      <div class="top">
        <h2>{{ game.name }}</h2>
        <span class="state" :class="[game.state, { live: playing(held, game.id) }]">
          {{ stateOf(game) }}
        </span>
        <span class="spacer" />
        <button
          v-if="game.state === 'disconnected' || game.state === 'outdated'"
          type="button"
          class="solid"
          :disabled="busy"
          @click="connect(game)"
        >
          {{ game.state === 'outdated' ? t('games.reconnect') : t('games.connect') }}
        </button>
        <button
          v-if="game.state === 'connected' || game.state === 'outdated'"
          type="button"
          class="ghost"
          :disabled="busy"
          @click="disconnect(game)"
        >
          {{ t('games.disconnect') }}
        </button>
      </div>
      <p v-if="restart === game.name" class="note" role="status">
        {{ t('games.restart', { game: game.name }) }}
      </p>
      <p v-if="game.launchOption && game.state !== 'notFound'" class="note">
        {{ t('games.launchOption', { game: game.name, option: game.launchOption }) }}
      </p>

      <template v-if="game.state !== 'notFound'">
        <!-- What it says now: the simplest way to see it works. -->
        <h3>{{ t('games.values') }}</h3>
        <dl v-if="gameSignals(held, game.id).length" class="values">
          <template v-for="s in gameSignals(held, game.id)" :key="s.name">
            <dt class="mono">{{ s.name }}</dt>
            <dd class="mono">{{ signalText(s.value) }}</dd>
          </template>
        </dl>
        <p v-else class="note">{{ t('games.quiet') }}</p>

        <template v-if="game.state === 'connected' || game.state === 'outdated'">
          <h3>{{ t('games.duringMatch') }}</h3>
          <p v-if="controlled.length === 0" class="note">{{ t('games.noDevice') }}</p>
          <div v-for="rule in ruleOf(game)" :key="rule.id" class="playing">
            <label>
              {{ t('games.show') }}
              <select
                :value="ruleEffect(rule).effect"
                :disabled="busy"
                @change="setEffect(game, ($event.target as HTMLSelectElement).value)"
              >
                <option v-if="otherEffect(game.id, rule)" :value="otherEffect(game.id, rule)!.id">
                  {{ otherEffect(game.id, rule)!.name }}
                </option>
                <option v-for="e in effectsFor(game.id)" :key="e.id" :value="e.id">{{ e.name }}</option>
              </select>
            </label>
            <span>{{ t('games.on') }}</span>
            <DevicesChip
              :devices="offeredDevices(ruleEffect(rule).effect)"
              :chosen="rule.devices"
              :known="boardsOf(rule.devices)"
              :disabled="busy"
              @change="(chosen) => setDevices(game, chosen)"
            />
            <button type="button" class="ghost" :disabled="busy" @click="attempt(rule)">
              {{ t('automations.try') }}
            </button>
            <PlacePicker
              class="where"
              :rule="rule"
              :boards="boardsOf(rule.devices)"
              screen="games"
              @place="(place) => setPlace(game, place)"
              @keys="(keys) => change(game, (r) => withKeys(r, keys))"
              @blend="(blend) => change(game, (r) => withRuleLook(r, { blend }))"
              @opacity="(opacity) => change(game, (r) => withRuleLook(r, { opacity }))"
            />
            <RuleSettings
              v-if="withSettings(rule)"
              :key="ruleEffect(rule).effect"
              class="where"
              :rule="rule"
              :effect="withSettings(rule)"
              :signals="held"
              :receiving="receiving"
              @change="(to) => change(game, to)"
            />
            <p class="note">{{ t('games.ruleNote') }}</p>
          </div>
          <p v-if="controlled.length && !gameRule(rules, game.id)" class="note">
            {{ t('games.unchanged') }}
            <button type="button" class="ghost small" :disabled="busy" @click="useDuringMatch(game)">
              {{ t('games.useEffect') }}
            </button>
          </p>
        </template>
      </template>
    </article>

    <FailureNote v-if="problem" @close="problem = null">{{ problem }}</FailureNote>
  </section>
</template>

<style scoped>
.page {
  display: flex;
  flex-direction: column;
  gap: var(--gap-3);
  padding: var(--gap-4);
  max-width: 820px;
}

.head h1 {
  margin: 0;
}

.lead {
  margin: var(--gap-1) 0 0;
  color: var(--text-muted);
}

.card {
  display: flex;
  flex-direction: column;
  gap: var(--gap-2);
  padding: var(--gap-3) var(--gap-4);
  background: var(--raised);
  border: 1px solid var(--line);
  border-radius: var(--r-lg);
}

.top {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--gap-3);
}

.top h2 {
  margin: 0;
  font-size: 16px;
}

h3 {
  margin: var(--gap-2) 0 0;
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.06em;
  text-transform: uppercase;
}

.spacer {
  flex: 1;
}

.state {
  color: var(--text-faint);
  font-size: 12px;
}

.state.connected {
  color: var(--ok);
}

.state.outdated {
  color: var(--warn);
}

.state.live {
  color: var(--accent);
  font-weight: 500;
}

.values {
  display: grid;
  grid-template-columns: max-content 1fr;
  gap: 2px var(--gap-3);
  margin: 0;
  font-size: 12px;
}

.values dd {
  margin: 0;
}

.mono {
  font-family: var(--font-mono);
}

.playing {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--gap-2) var(--gap-3);
  font-size: 13px;
}

.playing select {
  margin-left: var(--gap-2);
  padding: 4px var(--gap-2);
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-sm);
  color: var(--text);
  font: inherit;
}

.playing .where,
.playing .note {
  flex-basis: 100%;
}

.note {
  margin: 0;
  color: var(--text-faint);
  font-size: 12px;
}

.solid,
.ghost {
  padding: 6px var(--gap-3);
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

.solid:disabled,
.ghost:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
</style>
