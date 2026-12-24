<script setup lang="ts">
/**
 * Which devices something applies to, as a chip that opens a list: "Razer
 * DeathStalker V2 Pro", "3 devices". A row of checkboxes stops being readable
 * past two or three devices; a list stays one line whatever their number.
 *
 * At least one stays chosen: something applying to no device is something
 * switched off, which is said elsewhere.
 *
 * Disabled — while a choice is being saved — it keeps its list, open if it
 * was, its boxes greyed: replacing the list closed it after every box ticked.
 */
import { computed } from 'vue'

import type { DeviceRef } from '../api/types'
import { listedDevices, withDeviceToggled } from '../composables/applies'
import { ids } from '../composables/devicesPage'
import { t } from '../i18n'

const props = defineProps<{
  /** The devices to choose from. */
  devices: readonly (DeviceRef & { name: string })[]
  /** Names for those chosen and offered no more: listed too, to be taken away. */
  known: readonly (DeviceRef & { name: string })[]
  /** Those chosen now. */
  chosen: readonly DeviceRef[]
  disabled?: boolean
}>()

const emit = defineEmits<{ change: [devices: DeviceRef[]] }>()

const listed = computed(() => listedDevices(props.devices, props.chosen, props.known))
const picked = computed(() => listed.value.filter((d) => props.chosen.some((c) => ids(c) === ids(d))))

const text = computed(() => {
  if (picked.value.length === 1) return picked.value[0].name
  if (picked.value.length === listed.value.length && listed.value.length > 1) {
    return t('devices.chip.all', { n: listed.value.length })
  }
  return t('devices.chip.some', { n: picked.value.length }, picked.value.length)
})

function toggle(device: DeviceRef): void {
  const next = withDeviceToggled(props.chosen, props.devices, device)
  if (next) emit('change', next)
}
</script>

<template>
  <details class="chip">
    <summary
      :class="{ off: disabled }"
      :aria-label="`${t('devices.chip.label')}: ${text}`"
      :aria-disabled="disabled || undefined"
      @click="disabled && $event.preventDefault()"
    >
      {{ text }}
    </summary>
    <ul class="picker">
      <li v-for="d in listed" :key="ids(d)">
        <label>
          <input
            type="checkbox"
            :checked="picked.some((p) => ids(p) === ids(d))"
            :disabled="disabled || !withDeviceToggled(chosen, devices, d)"
            @change="toggle(d)"
          />
          {{ d.name }}
        </label>
      </li>
    </ul>
  </details>
</template>

<style scoped>
.chip {
  position: relative;
  display: inline-block;
}

summary,
.off {
  display: inline-block;
  list-style: none;
  padding: 3px var(--gap-2);
  border-radius: var(--r-md);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 500;
  white-space: nowrap;
}

summary {
  cursor: pointer;
}

summary::-webkit-details-marker {
  display: none;
}

summary:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.off {
  background: var(--raised-2);
  color: var(--text-faint);
  cursor: default;
}

.picker {
  position: absolute;
  z-index: 10;
  top: calc(100% + 4px);
  left: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 220px;
  max-height: 280px;
  overflow-y: auto;
  margin: 0;
  padding: var(--gap-2);
  list-style: none;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-md);
  box-shadow: 0 6px 20px rgb(0 0 0 / 18%);
}

.picker label {
  display: flex;
  align-items: center;
  gap: var(--gap-2);
  padding: 4px var(--gap-2);
  border-radius: var(--r-sm);
  white-space: nowrap;
  cursor: pointer;
}

.picker label:hover {
  background: var(--raised-2);
}
</style>
