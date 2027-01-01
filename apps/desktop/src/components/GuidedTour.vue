<script setup lang="ts">
/**
 * The tour of the tabs (`docs/design/welcome.md` §6): the window dims but for one
 * element, and a bubble says what it is for. It opens each screen by itself and
 * changes nothing in it.
 *
 * A modal `dialog`: the rest of the window is out of reach while it shows, by the
 * pointer and the keyboard alike, and Escape closes it.
 */
import { computed, nextTick, onBeforeUnmount, ref, useId, watch } from 'vue'
import { useRouter } from 'vue-router'

import { valveGames } from '../composables/games'
import { bubblePlace, tourStops, useTour, visiblePart, type Box } from '../composables/tour'
import { useWelcome } from '../composables/welcome'
import { t } from '../i18n'

/** Around the lit element, so that its border stays in the light. */
const MARGIN = 6

const router = useRouter()
const { at, start, close } = useTour()
const { leave: leaveGuide } = useWelcome()
const uid = useId()

const stops = computed(() => tourStops(valveGames.value))
const stop = computed(() => (typeof at.value === 'number' ? (stops.value[at.value] ?? null) : null))
const last = computed(() => at.value === stops.value.length - 1)

const title = computed(() => (stop.value ? t(`tour.${stop.value.id}.title`) : t('tour.offer.title')))
const text = computed(() =>
  stop.value ? t(`tour.${stop.value.id}.text`) : t('tour.offer.text', { n: stops.value.length }),
)

const dialog = ref<HTMLDialogElement | null>(null)
const bubble = ref<HTMLElement | null>(null)
const onward = ref<HTMLButtonElement | null>(null)

const hole = ref<Box | null>(null)
const place = ref({ left: 0, top: 0 })

/** The stop's element, if it is on screen: a folded column keeps its own in the document. */
function find(): Element | null {
  for (const name of stop.value?.targets ?? []) {
    for (const found of document.querySelectorAll(`[data-tour="${name}"]`)) {
      if (found.checkVisibility() && found.getBoundingClientRect().width > 0) return found
    }
  }
  return null
}

let frame = 0
let shown: Element | null = null
/** What scrolls or cuts the element: only what they show of it is lit. */
let cutters: Element[] = []
/** Where it was last brought into view. */
let stood: Box | null = null
/** The window's size when they were read. */
let width = 0
let height = 0

function cuttersOf(target: Element): Element[] {
  const found: Element[] = []
  for (let e = target.parentElement; e; e = e.parentElement) {
    if (getComputedStyle(e).overflow !== 'visible') found.push(e)
  }
  return found
}

/**
 * Followed at each frame rather than measured once: a screen just opened is
 * still reading its lists, and the window can be resized.
 */
function follow(): void {
  frame = requestAnimationFrame(follow)
  const target = find()
  const room = { width: window.innerWidth, height: window.innerHeight }
  // A smaller window scrolls in other places.
  if (target !== shown || room.width !== width || room.height !== height) {
    width = room.width
    height = room.height
    shown = target
    cutters = target ? cuttersOf(target) : []
    stood = null
  }
  // A screen reads its blocks one by one: those above can push it out of sight.
  if (target && !same(target.getBoundingClientRect(), stood)) {
    target.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    stood = target.getBoundingClientRect()
  }
  const next = target ? lit(target.getBoundingClientRect(), room) : null
  if (!same(next, hole.value)) hole.value = next
  if (!bubble.value) return
  const spot = bubblePlace(
    next,
    { width: bubble.value.offsetWidth, height: bubble.value.offsetHeight },
    room,
  )
  if (spot.left !== place.value.left || spot.top !== place.value.top) place.value = spot
}

/** The element and its margin, as far as the window and what scrolls let it be seen. */
function lit(r: Box, room: { width: number; height: number }): Box | null {
  const inside = cutters.map((e) => {
    const box = e.getBoundingClientRect()
    return {
      left: box.left + e.clientLeft,
      top: box.top + e.clientTop,
      width: e.clientWidth,
      height: e.clientHeight,
    }
  })
  if (visiblePart(r, inside) === null) return null
  const around = {
    left: r.left - MARGIN,
    top: r.top - MARGIN,
    width: r.width + 2 * MARGIN,
    height: r.height + 2 * MARGIN,
  }
  return visiblePart(around, [
    ...inside,
    { left: 2, top: 2, width: room.width - 4, height: room.height - 4 },
  ])
}

function same(a: Box | null, b: Box | null): boolean {
  if (a === null || b === null) return a === b
  return a.left === b.left && a.top === b.top && a.width === b.width && a.height === b.height
}

watch(
  at,
  async (now, before) => {
    if (now === null) {
      cancelAnimationFrame(frame)
      dialog.value?.close()
      // The tour ends where the lighting is chosen, whatever tab it was in.
      if (before !== 'offer') await router.push('/')
      return
    }
    if (before === null || before === undefined) {
      // The guide would stand where the first stops are.
      leaveGuide()
      await nextTick()
      dialog.value?.showModal()
      shown = null
      cancelAnimationFrame(frame)
      follow()
    }
    if (stop.value && router.currentRoute.value.path !== stop.value.route) {
      await router.push(stop.value.route)
    }
    await nextTick()
    onward.value?.focus({ preventScroll: true })
  },
)

function next(): void {
  if (at.value === 'offer') start()
  else if (last.value) close()
  else if (typeof at.value === 'number') at.value++
}

function back(): void {
  if (typeof at.value === 'number' && at.value > 0) at.value--
}

onBeforeUnmount(() => cancelAnimationFrame(frame))
</script>

<template>
  <!-- `close` as well: a second Escape closes a dialog without asking (`cancel`). -->
  <dialog
    ref="dialog"
    class="tour"
    :aria-labelledby="`${uid}-title`"
    @cancel.prevent="close"
    @close="close"
  >
    <template v-if="at !== null">
      <div
        class="hole"
        :class="{ none: hole === null }"
        :style="
          hole
            ? {
                left: `${hole.left}px`,
                top: `${hole.top}px`,
                width: `${hole.width}px`,
                height: `${hole.height}px`,
              }
            : {}
        "
      />
      <div ref="bubble" class="bubble" :style="{ left: `${place.left}px`, top: `${place.top}px` }">
        <!-- The focus stays on *Next*: the new text is what a screen reader has to say. -->
        <div aria-live="polite" aria-atomic="true">
          <h2 :id="`${uid}-title`">{{ title }}</h2>
          <p>{{ text }}</p>
        </div>
        <div class="buttons">
          <span v-if="stop" class="count">{{
            t('tour.progress', { n: Number(at) + 1, total: stops.length })
          }}</span>
          <button v-if="!last" type="button" class="quiet" @click="close">
            {{ stop ? t('tour.quit') : t('tour.offer.later') }}
          </button>
          <button v-if="stop && at !== 0" type="button" class="ghost" @click="back">
            {{ t('tour.back') }}
          </button>
          <button ref="onward" type="button" class="solid" @click="next">
            {{ stop ? (last ? t('tour.done') : t('tour.next')) : t('tour.offer.start') }}
          </button>
        </div>
      </div>
    </template>
  </dialog>
</template>

<style scoped>
/* The whole window, so that the hole and the bubble are placed in its pixels. */
.tour {
  position: fixed;
  inset: 0;
  width: 100vw;
  max-width: none;
  height: 100vh;
  max-height: none;
  margin: 0;
  padding: 0;
  border: 0;
  overflow: hidden;
  background: transparent;
  color: var(--text);
}

.tour::backdrop {
  background: transparent;
}

/* The shade is the element's shadow: one box says both what is lit and what is not. */
.hole {
  position: absolute;
  border: 2px solid var(--accent);
  border-radius: var(--r-lg);
  box-shadow: 0 0 0 200vmax rgb(8 7 12 / 62%);
  transition:
    left 200ms ease-out,
    top 200ms ease-out,
    width 200ms ease-out,
    height 200ms ease-out;
}

.hole.none {
  left: 50%;
  top: 50%;
  border: 0;
}

.bubble {
  position: absolute;
  width: 320px;
  max-width: calc(100vw - 16px);
  padding: var(--gap-4);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-lg);
  background: var(--raised);
  box-shadow: var(--shadow);
}

h2 {
  margin: 0 0 var(--gap-1);
  font-size: 16px;
  font-weight: 600;
}

p {
  margin: 0;
  color: var(--text-muted);
}

.buttons {
  display: flex;
  flex-wrap: wrap;
  gap: var(--gap-2);
  align-items: center;
  justify-content: flex-end;
  margin-top: var(--gap-4);
}

.count {
  margin-right: auto;
  color: var(--text-muted);
  font-size: 13px;
}

.solid,
.ghost,
.quiet {
  min-height: 32px;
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

.quiet {
  color: var(--text-muted);
}

.ghost:hover,
.quiet:hover {
  color: var(--text);
  background: var(--raised-2);
}

@media (prefers-reduced-motion: reduce) {
  .hole {
    transition: none;
  }
}
</style>
