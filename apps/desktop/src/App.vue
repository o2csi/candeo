<script setup lang="ts">
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'

import * as api from './api/candeo'
import { warn, message } from './api/journal'
import { controlledSummary } from './composables/deviceStatus'
import { useDevice } from './composables/useDevice'
import { replacing, useSettings } from './composables/useSettings'
import { useTheme } from './composables/useTheme'
import { useUpdateCheck } from './composables/useUpdateCheck'
import type { ThemeSetting } from './api/candeo'
import { refreshLibrary } from './editor/library'
import { refreshFirmwareEffects } from './composables/useEffects'
import { refreshGames, valveGames } from './composables/games'
import AssistantRequest from './components/AssistantRequest.vue'
import FailureNote from './components/FailureNote.vue'
import GuidedTour from './components/GuidedTour.vue'
import { t } from './i18n'

const route = useRoute()
const { devices, error, restore } = useDevice()
const { reload, dropEffect } = useSettings()
const { theme, choose: chooseTheme } = useTheme()
const { status: update, found, start: startUpdateCheck } = useUpdateCheck()

/** In the order a switch reads: follow the system, or force one side. */
const THEMES: readonly ThemeSetting[] = ['system', 'light', 'dark']

/**
 * The controlled-device count lives in the window title, not in the window:
 * it is read at a glance in the title bar and the taskbar, and each device card
 * already says its own state. The version is beside it, so a screenshot or
 * someone asking for help tells which Candeo it is. Here rather than in a view,
 * since this component lives as long as the webview.
 */
watch(
  // Follows the language too: the summary is translated as it is computed.
  () => controlledSummary(devices.value),
  (summary) => {
    getCurrentWindow()
      .setTitle(t('app.title', { build: __BUILD__, summary }))
      .catch((e: unknown) => warn('App', `window title not updated: ${message(e, 'en')}`, e))
  },
  { immediate: true },
)

/** The newer version, while there is one to update to. */
const newer = computed(() => (found.value?.state === 'newer' ? found.value.release : null))

const updateProblem = ref<unknown>(null)

/** Opens where this copy of Candeo is updated from: the Store, or the release. */
async function openUpdate(url: string): Promise<void> {
  updateProblem.value = null
  try {
    await (update.value?.store ? api.openStorePage() : api.openRelease(url))
  } catch (e) {
    warn('App', `update page not opened: ${message(e, 'en')}`, e)
    updateProblem.value = e
  }
}

/** The editor takes the whole window: it is a mode, not a tab. */
const full = computed(() => route.meta.full === true)


onMounted(() => {
  void restore()
  // Whether a newer version is published, asked here rather than in Settings:
  // what it is for is telling someone who would not have gone looking (#139).
  // It says nothing when the setting is off, and never interrupts: a
  // notification once per version, and a button until the update is done (#541).
  startUpdateCheck().catch((e: unknown) =>
    warn('App', `version not checked: ${message(e, 'en')}`, e),
  )
  // Effects dropped in the folder are compiled now, not when the gallery opens:
  // the tray only offers what is compiled, and it may be all someone uses.
  refreshLibrary().catch((e: unknown) =>
    warn('App', `library not compiled: ${message(e, 'en')}`, e),
  )
  // What names a firmware effect a rule shows, on whichever device.
  void refreshFirmwareEffects()
  // Whether the Games tab shows.
  void refreshGames()

  // The state can change **without the window**: the notification area icon
  // starts, stops and turns off without it. And the window now outlives it
  // folded away — its snapshot can therefore age for days before coming back
  // on screen. What the engine says is already polled again every second; what
  // is not is what is only read on mount.
  //
  // No unsubscription: this component lives as long as the web view, and a
  // destroyed web view takes its listeners with it. Setting one here means
  // setting one per page loaded, so one.
  void api
    .onStateChanged(() => {
      void restore()
      void reload()
    })
    .catch((e: unknown) => {
      // Degraded but working: the window will show the state from its mount
      // until it is reopened. Nothing to show on screen — the user can do
      // nothing about it —, but a log that explains it avoids hunting for a
      // write failure where there is only a missing listener.
      warn('App', `no resynchronisation after changes made outside the window: ${message(e, 'en')}`, e)
    })

  // What an assistant changed. Presets, the applied effects and their settings
  // live in the settings every screen shares; the effects are read again by the
  // gallery, which alone lists them.
  void api
    .onLibraryChanged((change) => {
      if (change.part === 'effects') return
      // As after a deletion made here: an effect created again under that name
      // starts from its defaults.
      if (change.part === 'deleted') dropEffect(change.effect)
      void reload()
    })
    .catch(() => null)
})
</script>

<template>
  <div class="app" :class="{ full }">
    <nav v-if="!full" class="rail" :inert="replacing || undefined">
      <RouterLink to="/" class="tab">{{ t('app.tabs.effects') }}</RouterLink>
      <RouterLink to="/automations" class="tab">{{ t('app.tabs.automations') }}</RouterLink>
      <RouterLink to="/devices" class="tab">{{ t('app.tabs.devices') }}</RouterLink>
      <RouterLink v-if="valveGames" to="/games" class="tab">{{ t('app.tabs.games') }}</RouterLink>
      <RouterLink to="/activity" class="tab">{{ t('app.tabs.activity') }}</RouterLink>
      <RouterLink to="/settings" class="tab">{{ t('app.tabs.settings') }}</RouterLink>

      <span class="spacer" />

      <button
        v-if="newer"
        type="button"
        class="update"
        :aria-label="t('update.button', { version: newer.version })"
        :title="t('update.button', { version: newer.version })"
        @click="openUpdate(newer.url)"
      >
        <svg
          viewBox="0 0 16 16"
          width="14"
          height="14"
          aria-hidden="true"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path d="M8 13V3M3.75 7.25 8 3l4.25 4.25" />
        </svg>
        <span class="update-text">{{ t('update.button', { version: newer.version }) }}</span>
      </button>

      <!--
        The theme, reachable from every screen. What the close button does is
        said by a system notification on the first close instead (#110).
      -->
      <div class="theme" role="group" :aria-label="t('app.theme.label')">
        <button
          v-for="option in THEMES"
          :key="option"
          type="button"
          class="theme-option"
          :aria-pressed="theme === option"
          :aria-label="t(`app.theme.${option}`)"
          :title="t(`app.theme.${option}`)"
          @click="chooseTheme(option)"
        >
          <svg
            viewBox="0 0 16 16"
            width="14"
            height="14"
            aria-hidden="true"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <template v-if="option === 'system'">
              <rect x="1.75" y="2.5" width="12.5" height="8.5" rx="1.25" />
              <path d="M5.5 13.75h5M8 11v2.75" />
            </template>
            <template v-else-if="option === 'light'">
              <circle cx="8" cy="8" r="2.75" />
              <path
                d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.06 1.06M11.54 11.54l1.06 1.06M3.4 12.6l1.06-1.06M11.54 4.46l1.06-1.06"
              />
            </template>
            <path v-else d="M13.25 9.75A5.5 5.5 0 0 1 6.25 2.75a5.5 5.5 0 1 0 7 7Z" />
          </svg>
        </button>
      </div>
    </nav>

    <main class="body">
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <FailureNote
        v-if="updateProblem"
        class="update-problem"
        :failure="updateProblem"
        @close="updateProblem = null"
      />
      <RouterView />
    </main>

    <AssistantRequest />
    <GuidedTour />
  </div>
</template>

<style scoped>
.app {
  display: grid;
  grid-template-rows: auto 1fr;
  height: 100%;
}

.app.full {
  grid-template-rows: 1fr;
}

.rail {
  display: flex;
  gap: var(--gap-2);
  align-items: center;
  padding: 0 var(--gap-4);
  background: var(--raised);
  border-bottom: 1px solid var(--line);
  height: 48px;
}

.tab {
  padding: 5px var(--gap-3);
  border-radius: var(--r-md);
  color: var(--text-muted);
  text-decoration: none;
  white-space: nowrap;
}

.tab:hover {
  color: var(--text);
  background: var(--raised-2);
}

.tab.router-link-active {
  color: var(--accent);
  background: var(--accent-soft);
}

.spacer {
  flex: 1;
}

.update {
  display: flex;
  flex: none;
  gap: 6px;
  align-items: center;
  height: 30px;
  padding: 0 10px;
  border-radius: var(--r-md);
  color: var(--accent);
  background: var(--accent-soft);
  white-space: nowrap;
}

.update:hover {
  color: var(--text);
}

.update svg {
  flex: none;
}

/* The tabs come first: the arrow alone keeps its name for who points at it or
   hears it. */
@media (max-width: 1000px) {
  .update-text {
    display: none;
  }
}

.update-problem {
  margin: var(--gap-3) var(--gap-4) 0;
}

/* Every tab in French at the narrowest the window goes, 640 px. */
@media (max-width: 800px) {
  .rail {
    gap: 0;
    padding: 0 var(--gap-2);
  }

  .tab {
    padding: 5px var(--gap-2);
    font-size: 13px;
  }
}

.theme {
  display: flex;
  flex: none;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--line);
  border-radius: var(--r-md);
}

.theme-option {
  display: grid;
  place-items: center;
  width: 26px;
  height: 24px;
  border-radius: calc(var(--r-md) - 2px);
  color: var(--text-muted);
}

.theme-option:hover {
  color: var(--text);
  background: var(--raised-2);
}

.theme-option[aria-pressed='true'] {
  color: var(--accent);
  background: var(--accent-soft);
}

.body {
  overflow: auto;
  min-height: 0;
}

.error {
  margin: var(--gap-3) var(--gap-4) 0;
  padding: var(--gap-3);
  border: 1px solid var(--bad);
  border-radius: var(--r-md);
  background: color-mix(in srgb, var(--bad) 10%, transparent);
  color: var(--text);
  font-size: 13px;
}
</style>
