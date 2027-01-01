/**
 * Whether a newer version is published (#139), and telling it once (#541).
 *
 * The state is shared by the whole window: the check runs when the application
 * starts, then once a day, if the setting is on. Settings and the button at the
 * top of the window show what it found rather than asking again. Turned off,
 * nothing is ever requested.
 */

import { ref } from 'vue'

import { getUpdateCheck, notifyUpdate, setCheckForUpdates, type UpdateCheck } from '../api/candeo'
import { message, warn } from '../api/journal'
import { isNewer, latestRelease, type Release } from '../api/version'

/** What the check found, as Settings reads it. */
export type Found =
  | { state: 'upToDate' }
  | { state: 'newer'; release: Release }
  | { state: 'failed' }
  /** Versions this build cannot compare — a pre-release, a name. */
  | { state: 'unreadable'; release: Release }

const HOUR = 60 * 60 * 1000
const DAY = 24 * HOUR

/** The last version someone was told of, in this window's storage. */
const TOLD = 'candeo.update.told'

const status = ref<UpdateCheck | null>(null)
const found = ref<Found | null>(null)
const asking = ref(false)

/** When GitHub last answered; a failure leaves it, so that the next hour asks again. */
let answered: number | null = null
/** One launch, one first check, whatever mounts this. */
let started = false
let timer: ReturnType<typeof setInterval> | undefined
/** Which request counts: turning the setting off drops the one under way. */
let round = 0

/** What a release is for the version running. */
function judge(release: Release, running: UpdateCheck): Found {
  const newer = isNewer(running.version, release.version)
  if (newer === null) {
    return { state: 'unreadable', release }
  }
  // A release precedes the Store by hours or days: until the Store has it, the
  // version running is the latest it offers.
  return newer && (!running.store || release.inStore)
    ? { state: 'newer', release }
    : { state: 'upToDate' }
}

/** Notes that a version was told; false when it already had been. */
function firstTime(version: string): boolean {
  try {
    if (localStorage.getItem(TOLD) === version) {
      return false
    }
    localStorage.setItem(TOLD, version)
  } catch {
    // Storage refused: told at each launch rather than never.
  }
  return true
}

async function ask(byHand: boolean): Promise<void> {
  const running = status.value
  if (asking.value || !running) {
    return
  }
  const mine = ++round
  asking.value = true
  if (byHand) {
    found.value = null
  }
  try {
    const release = await latestRelease(running.latest)
    if (mine !== round) {
      return
    }
    answered = Date.now()
    const now = judge(release, running)
    found.value = now
    // Asked by hand, the answer is already under someone's eyes.
    if (now.state === 'newer' && firstTime(release.version) && !byHand) {
      notifyUpdate(release.version).catch((e: unknown) =>
        warn('updates', `new version not announced: ${message(e, 'en')}`, e),
      )
    }
  } catch {
    // What failed — no network, GitHub answering something else — belongs to
    // the moment, not to a bug report: Settings says it could not check. A
    // newer version already found is still there.
    if (mine === round && found.value?.state !== 'newer') {
      found.value = { state: 'failed' }
    }
  } finally {
    if (mine === round) {
      asking.value = false
    }
  }
}

/** Asks when the setting is on and the last answer is a day old. */
function askWhenDue(): void {
  const { available, enabled } = status.value ?? { available: false, enabled: false }
  if (available && enabled && (answered === null || Date.now() - answered >= DAY)) {
    void ask(false)
  }
}

export function useUpdateCheck() {
  /**
   * Reads the setting, and asks at launch if it is on, then once a day.
   *
   * Called when the application starts, not when Settings opens: what this is
   * for is telling someone who would not have gone looking. Looked at every hour
   * rather than in a day's time: a computer asleep stops the clock.
   */
  async function start(): Promise<void> {
    status.value = await getUpdateCheck()
    timer ??= setInterval(askWhenDue, HOUR)
    if (started || !status.value.available || !status.value.enabled) {
      return
    }
    started = true
    await ask(false)
  }

  /** Asks now, whatever the setting says: that is what the button is for. */
  async function checkNow(): Promise<void> {
    started = true
    await ask(true)
  }

  /** Turns the check on or off, and asks straight away when turning it on. */
  async function choose(on: boolean): Promise<void> {
    await setCheckForUpdates(on)
    status.value = status.value ? { ...status.value, enabled: on } : await getUpdateCheck()
    if (on) {
      await checkNow()
    } else {
      round++
      asking.value = false
      found.value = null
    }
  }

  return { status, found, asking, start, checkNow, choose }
}

/** Test seam: the shared state outlives a component, so tests reset it. */
export function forgetUpdateCheck(): void {
  status.value = null
  found.value = null
  asking.value = false
  answered = null
  started = false
  clearInterval(timer)
  timer = undefined
}
