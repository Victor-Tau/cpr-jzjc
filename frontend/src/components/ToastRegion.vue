<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import { CircleAlert, CircleCheck, X } from '@lucide/vue'

/*
 * Page-level feedback. Errors stay until dismissed; success messages leave on
 * their own after a reading-time delay that pauses while hovered or focused.
 * The live region is always mounted so assistive tech announces new messages.
 */
const props = defineProps<{ error: string; notice: string }>()
const emit = defineEmits<{ 'close-error': []; 'close-notice': [] }>()

let timer: ReturnType<typeof setTimeout> | undefined
const held = ref(false)
const readingTime = (text: string) => Math.min(12000, 4000 + text.length * 90)

function schedule(delay = readingTime(props.notice)) {
  clearTimeout(timer)
  if (props.notice && !held.value) timer = setTimeout(() => emit('close-notice'), delay)
}
function hold(on: boolean) {
  held.value = on
  if (on) clearTimeout(timer)
  else schedule(2500)
}
// A message that arrives while the previous one is still animating out
// replaces it at once, so the same text is never on screen twice.
const leaving = new Set<() => void>()
function onLeave(el: Element, done: () => void) {
  const finish = () => { leaving.delete(finish); done() }
  leaving.add(finish)
  el.addEventListener('transitionend', finish, { once: true })
  setTimeout(finish, 400)
}
const flushLeaving = () => { for (const finish of [...leaving]) finish() }
watch(() => props.notice, text => { if (text) flushLeaving(); held.value = false; schedule() })
watch(() => props.error, text => { if (text) flushLeaving() })
onBeforeUnmount(() => clearTimeout(timer))
</script>

<template>
  <div class="toast-region" aria-live="polite">
    <TransitionGroup name="ui-toast" @leave="onLeave">
      <div v-if="error" key="error" class="toast tone-danger" role="alert">
        <CircleAlert :size="17" aria-hidden="true" />
        <span class="toast-text">{{ error }}</span>
        <button type="button" class="toast-close" aria-label="关闭错误提示" @click="emit('close-error')"><X :size="14" aria-hidden="true" /></button>
      </div>
      <div v-if="notice" :key="`notice:${notice}`" class="toast tone-success" role="status"
        @pointerenter="hold(true)" @pointerleave="hold(false)" @focusin="hold(true)" @focusout="hold(false)">
        <CircleCheck :size="17" aria-hidden="true" />
        <span class="toast-text">{{ notice }}</span>
        <button type="button" class="toast-close" aria-label="关闭提示" @click="emit('close-notice')"><X :size="14" aria-hidden="true" /></button>
      </div>
    </TransitionGroup>
  </div>
</template>

<style scoped>
.toast-region {
  position: fixed; z-index: 60; top: calc(var(--visible-top, 0px) + var(--sticky-top) + 12px); right: var(--page-pad);
  display: grid; justify-items: end; gap: 8px; width: min(380px, calc(100vw - 24px));
  pointer-events: none;
}
.toast {
  display: flex; align-items: flex-start; gap: 10px; width: 100%;
  padding: 11px 10px 11px 14px; border-radius: var(--radius-card);
  background: var(--material-raised); -webkit-backdrop-filter: var(--blur-material); backdrop-filter: var(--blur-material);
  box-shadow: var(--shadow-raised); color: var(--label);
  font-size: 13px; line-height: 1.55; pointer-events: auto;
}
.toast > svg { margin-top: 1px; }
.toast.tone-success > svg { color: var(--green); }
.toast.tone-danger > svg { color: var(--red); }
.toast.tone-danger { box-shadow: var(--shadow-raised), inset 3px 0 0 var(--red); }
.toast-text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.toast-close {
  display: grid; place-items: center; flex: none; width: 24px; height: 24px; margin: -2px -2px -2px 0;
  padding: 0; border: 0; border-radius: var(--radius-sm); background: transparent; color: var(--label-3); cursor: pointer;
  transition: background-color var(--dur-hover) var(--ease-out), color var(--dur-hover) var(--ease-out);
}
.toast-close:hover { background: var(--fill-1); color: var(--label); }
.toast-close:active { background: var(--fill-2); }
@media (pointer: coarse) { .toast-close { width: 36px; height: 36px; margin: -8px -6px -8px 0; } }
@media (max-width: 685px) {
  .toast-region { top: calc(var(--visible-top, 0px) + 12px); right: 12px; left: 12px; width: auto; }
}
</style>
