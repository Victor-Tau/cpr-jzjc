<script setup lang="ts">
import { computed } from 'vue'
import { CircleDashed, CircleCheck, CircleMinus, SlidersHorizontal, Shield, Zap } from '@lucide/vue'
import type { TriggerSource } from '../types'
import { date } from '../api'

const props = defineProps<{ trigger: TriggerSource; source?: string; when: string }>()
const passive = computed(() => props.source === 'passive' || String(props.trigger.code).startsWith('WS top_p='))
// Reports persist the passive observation as a single message. Keep unfamiliar
// formats and request-log errors intact, including any original punctuation.
const observation = computed(() => {
  if (!passive.value) return null
  const fields = props.trigger.message?.match(/^上游模型 (.+) · (HTTP|WebSocket|WS) · (.+?) · top_p = ([^·]+) · Safety Buffering = (.+)$/)
  if (!fields) return null
  const [, model, transport, reason, sample, safety] = fields
  const http = transport === 'HTTP'
  const missing = (value: string) => ['无', '缺失', '未返回'].includes(value)
  return {
    model, transport, reason,
    signals: [
      { label: 'top_p', icon: SlidersHorizontal,
        value: missing(sample) ? '缺失' : sample,
        state: missing(sample) ? 'missing' : sample.includes('忽略') ? 'ignored' : 'value' },
      { label: 'Safety Buffering', icon: Shield,
        value: !http ? '不适用' : safety === 'true' ? '已开启' : safety === 'false' ? '已关闭' : missing(safety) ? '未返回' : safety,
        state: !http ? 'ignored' : safety === 'true' ? 'enabled' : safety === 'false' ? 'disabled' : missing(safety) ? 'missing' : 'value' },
    ],
  }
})
</script>

<template>
  <section class="rpt-trigger" aria-label="触发来源">
    <div class="rpt-trigger-head">
      <Zap :size="15" aria-hidden="true" />
      <b>触发来源</b>
      <span v-if="observation" class="pill tone-primary">被动检测</span>
      <span v-else class="pill tone-warning trigger-code">{{ typeof trigger.code === 'number' ? 'HTTP ' + trigger.code : trigger.code }}</span>
      <span class="rpt-trigger-time" :title="date(trigger.observedAt)">{{ when }}观察到</span>
    </div>
    <div v-if="observation" class="observation" role="group" aria-label="监测信息">
      <div class="model-line">
        <span>上游模型</span><strong class="selectable">{{ observation.model }}</strong>
        <span class="pill tone-neutral">{{ observation.transport }}</span>
      </div>
      <div class="reason"><span>命中条件</span><b>{{ observation.reason }}</b></div>
      <dl class="signals">
        <div v-for="signal in observation.signals" :key="signal.label" class="signal" :class="signal.state">
          <dt><component :is="signal.icon" :size="14" aria-hidden="true" />{{ signal.label }}</dt>
          <dd>
            <CircleDashed v-if="signal.state === 'missing'" :size="14" aria-hidden="true" />
            <CircleCheck v-else-if="signal.state === 'enabled'" :size="14" aria-hidden="true" />
            <CircleMinus v-else-if="signal.state !== 'value'" :size="14" aria-hidden="true" />
            {{ signal.value }}
          </dd>
        </div>
      </dl>
    </div>
    <dl class="rpt-kv">
      <div><dt>请求 ID</dt><dd class="mono selectable">{{ trigger.requestId || '—' }}</dd></div>
      <div v-if="!observation && trigger.message"><dt>{{ passive ? '监测信息' : '错误信息' }}</dt><dd>{{ trigger.message }}</dd></div>
    </dl>
  </section>
</template>

<style scoped>
.observation { display:grid; gap:10px; margin:12px 0; font-size:13px; overflow-wrap:anywhere; }
.model-line, .reason, .signal dt, .signal dd { display:flex; flex-wrap:wrap; align-items:center; gap:6px; }
.model-line > span:first-child, .reason > span { color:var(--label-2); margin-right:6px; }
.model-line strong { color:var(--label); font-weight:600; min-width:0; }
.reason b { background:var(--orange-tint); color:var(--orange-text); padding:3px 8px; border-radius:7px; font-weight:600; }
.signals { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,190px),1fr)); gap:8px; margin:0; }
.signal { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:6px; padding:10px 12px; border-radius:12px; background:var(--neutral-tint); color:var(--label-2); }
.signal dt { font-size:12px; font-weight:500; }
.signal dd { font-size:13px; font-weight:600; font-variant-numeric:tabular-nums; margin:0; }
.value { background:var(--accent-tint); color:var(--accent); }
.enabled { background:var(--green-tint); color:var(--green-text); }
.disabled { background:var(--orange-tint); color:var(--orange-text); }
.missing { background:var(--surface-fill); }
.missing dd { color:var(--orange-text); }
</style>
