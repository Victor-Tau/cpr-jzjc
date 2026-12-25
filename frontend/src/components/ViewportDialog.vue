<script setup lang="ts">
import { ref, watch } from 'vue'
import { ZDialog } from '@codex-proxy/ui/dialog'
import { useVisibleArea } from '../visible-area'

defineProps<{ title: string; width: string }>()
const open = defineModel<boolean>({ required: true })
const visible = ref(false)

// ZDialog focuses its first control on mount. Defer mounting until the
// visible part of CPR's scrolling iframe has been measured.
let opener: HTMLElement | null = null
watch(open, requested => { if (!requested) visible.value = false })
useVisibleArea(open, () => {
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
  visible.value = true
})

function restoreFocus() {
  // Return focus before the library's after-leave hook can scroll CPR back
  // to a row that is no longer on screen.
  if (opener?.isConnected && (document.activeElement === document.body || document.activeElement?.closest('[aria-modal]'))) {
    opener.focus({ preventScroll: true })
  }
  opener = null
}
</script>

<template>
  <ZDialog :model-value="visible" :title="title" :width="width" @update:model-value="open = $event" @close="restoreFocus">
    <slot />
    <template v-if="$slots.footer" #footer><slot name="footer" /></template>
  </ZDialog>
</template>
