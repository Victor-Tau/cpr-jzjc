<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ChevronRight, CircleAlert, Radio, RefreshCw, Search, SearchX, Shield, SlidersHorizontal } from '@lucide/vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZInput } from '@codex-proxy/ui/input'
import { ZPagination } from '@codex-proxy/ui/pagination'
import { api, date } from '../api'
import type { Account, ErrorTrigger, PassiveAccount, PassiveStatus } from '../types'

const props = defineProps<{ accounts: Account[]; errorTrigger?: ErrorTrigger }>()
const emit = defineEmits<{ error: [message: string] }>()
const observations = ref<PassiveStatus>({accounts:[], dropped:0})
const refreshing = ref(false)
const resetting = ref('')
const observedFilter = ref('')
const accountNames = computed(() => new Map(props.accounts.map(a => [a.id, a.email || a.name])))
const passiveReasons: Record<string,string> = {
  'top_p 命中':'采样值符合复测条件', 'top_p 未命中':'采样值不符合复测条件',
  'Safety 已开启':'安全缓冲已开启', 'Safety 已关闭':'安全缓冲已关闭',
  'Safety 缺失':'上游没有返回安全缓冲标记', 'Safety 缺失且 top_p 命中':'缺少安全缓冲标记，采样值也符合复测条件',
  'HTTP 条件未命中':'HTTP 信号不符合复测条件',
  safety_buffering_enabled:'安全缓冲已开启', safety_buffering_false:'安全缓冲已关闭',
  safety_buffering_absent:'有上游 HTTP 头，缺少安全缓冲信号',
  safety_buffering_absent_and_top_p_098:'缺少安全缓冲信号且 top_p 接近 0.98',
  top_p_098:'top_p 接近 0.98', top_p_1_0:'top_p 接近 1.0',
}
async function refreshPassive(reset?:PassiveAccount) {
  if (refreshing.value) return
  refreshing.value=true
  try {
    if (reset) {
      await api.resetPassive(reset.accountId,reset.requestId)
      observations.value.accounts = observations.value.accounts.filter(a => a.accountId !== reset.accountId)
    } else observations.value = await api.passive()
    resetting.value=''
  } catch (e) { emit('error',(e as Error).message) }
  finally { refreshing.value=false }
}
onMounted(() => refreshPassive())

const categories = ['全部', '命中', '未命中', '其他'] as const
const category = ref<typeof categories[number]>('全部')
const page = ref(1), size = ref(20)
const expanded = ref<PassiveAccount>()
const time = new Intl.DateTimeFormat('zh-CN', { month:'2-digit', day:'2-digit', hour:'2-digit', minute:'2-digit', second:'2-digit', hourCycle:'h23' })
const status = (a: PassiveAccount) => !a.inScope ? '范围外' : a.matched == null ? '旧观测' : a.matched ? '命中' : '未命中'
const countLabel = (a: PassiveAccount) => `总请求数 ${a.normalCount + a.abnormalCount}，正常 ${a.normalCount}，异常 ${a.abnormalCount}`
const safety = (s: PassiveAccount['signals']) => s.websocket ? '不适用' : s.safety == null ? (s.trustedHttp ? '未返回' : '无法确认') : s.safety ? '已开启' : '已关闭'
const matched = computed(() => {
  const query = observedFilter.value.trim().toLowerCase()
  return observations.value.accounts.filter(a => !query ||
    [a.accountId, a.model, a.requestId, accountNames.value.get(a.accountId)].join(' ').toLowerCase().includes(query))
})
const counts = computed(() => {
  const result = { 全部:matched.value.length, 命中:0, 未命中:0, 其他:0 }
  for (const a of matched.value) {
    const label = status(a)
    result[label === '范围外' || label === '旧观测' ? '其他' : label]++
  }
  return result
})
const filtered = computed(() => matched.value.filter(a => {
  if (category.value === '其他') return !a.inScope || a.matched == null
  return category.value === '全部' || status(a) === category.value
}).sort((a,b) => Number(b.inScope)-Number(a.inScope) || b.at-a.at))
const rows = computed(() => filtered.value.slice((page.value-1)*size.value, page.value*size.value))
watch([category,observedFilter,size], () => { page.value=1 })
watch(filtered, list => { page.value=Math.min(page.value,Math.max(1,Math.ceil(list.length/size.value))) })
watch(rows, list => { if (expanded.value && !list.includes(expanded.value)) toggle() })
function toggle(row?: PassiveAccount) {
  resetting.value=''
  expanded.value=expanded.value === row ? undefined : row
}
</script>

<template>
  <section class="view panel monitor" aria-labelledby="observations-title" :aria-busy="refreshing">
    <header class="panel-head">
      <div class="panel-title">
        <span class="panel-icon"><Radio :size="18" aria-hidden="true" /></span>
        <h2 id="observations-title">请求观测</h2>
      </div>
      <ZButton :loading="refreshing" @click="refreshPassive()"><template #icon><RefreshCw :size="15" /></template>刷新观测</ZButton>
    </header>
    <p class="caption">请求数按账户累计有效观测，依次为总数 / 正常（未命中）/ 异常（命中）。异常仅表示符合复测条件。其余列显示最近一次观测。</p>
    <p v-if="errorTrigger?.passive && errorTrigger.error" class="notice tone-danger" role="alert"><CircleAlert :size="15" />{{ errorTrigger.error }}</p>
    <p v-if="observations.scopePending" class="notice tone-warning" role="status">暂时无法读取账户列表，稍后会自动重试。</p>
    <p v-if="observations.dropped" class="notice tone-warning" role="status">缓存已满，已跳过 {{ observations.dropped }} 条观测。</p>
    <div class="tools">
      <div class="nav-tabs" role="group" aria-label="观测状态" :style="{ '--tab-count': categories.length, '--tab-index': categories.indexOf(category) }">
        <span class="nav-thumb" aria-hidden="true" />
        <button v-for="label in categories" :key="label" type="button" class="nav-tab" :class="{ active: category===label }"
          :aria-pressed="category===label" @click="category=label">
          {{ label }} <b class="tabular">{{ counts[label] }}</b>
        </button>
      </div>
      <ZInput v-model="observedFilter" class="search" clearable aria-label="筛选被动观测" placeholder="搜索账户、模型或请求 ID"><template #prefix><Search :size="15" /></template></ZInput>
    </div>
    <div v-if="!rows.length" class="empty" role="status">
      <SearchX v-if="observedFilter || category !== '全部'" :size="30" /><Radio v-else :size="30" />
      <span v-if="refreshing">正在读取观测…</span>
      <template v-else-if="observedFilter || category !== '全部'">
        <span>没有找到匹配的记录。</span>
        <ZButton variant="text" @click="observedFilter=''; category='全部'">清除筛选</ZButton>
      </template>
      <span v-else>{{ errorTrigger?.passive ? '暂无记录。收到符合规则的请求后，点击「刷新观测」查看。' : '暂无记录。可在「参数配置 → 触发方式 → 被动检测」启用观测。' }}</span>
    </div>
    <div v-else :key="category" class="records" role="region" aria-label="账户观测列表">
      <div class="line captions" aria-hidden="true"><span>账户</span><span>上游模型</span><span>请求数</span><span>协议</span><span class="preview">top_p</span><span class="preview">Safety Buffering</span><span>观测时间</span><span>规则结果</span></div>
      <article v-for="(a,index) in rows" :key="a.accountId" :class="{ opened:expanded===a }">
        <button type="button" class="line row" :aria-expanded="expanded===a" :aria-controls="'signals-'+index" @click="toggle(a)">
          <strong :title="accountNames.get(a.accountId) || a.accountId">{{ accountNames.get(a.accountId) || a.accountId }}</strong>
          <span class="model" :title="a.model">{{ a.model }}</span>
          <span class="request-count tabular" :title="countLabel(a)" :aria-label="countLabel(a)">
            <span>{{ a.normalCount + a.abnormalCount }}</span>/<span class="normal">{{ a.normalCount }}</span>/<span class="abnormal">{{ a.abnormalCount }}</span>
          </span>
          <span class="pill sm protocol" :class="a.signals.websocket ? 'tone-primary' : 'tone-neutral'">{{ a.signals.websocket ? 'WS' : 'HTTP' }}</span>
          <span class="preview tabular">{{ a.signals.explicit ? '已忽略' : a.signals.topP ?? '未返回' }}</span>
          <span class="preview" :class="{ muted: a.signals.websocket }">{{ safety(a.signals) }}</span>
          <time class="tabular" :title="date(a.at)">{{ time.format(a.at) }}</time>
          <span class="pill dot result" :class="!a.inScope || a.matched == null ? 'tone-neutral' : a.matched ? 'tone-warning' : 'tone-success'">{{ status(a) }}</span>
          <ChevronRight class="arrow" :size="16" aria-hidden="true" />
        </button>
        <div :id="'signals-'+index" class="drawer" :inert="expanded!==a">
          <div class="clip">
            <div class="details">
              <div class="facts">
                <span class="signal"><SlidersHorizontal :size="14" />top_p <b class="tabular">{{ a.signals.topP ?? '未返回' }}</b></span>
                <span class="signal"><Shield :size="14" />Safety Buffering <b>{{ safety(a.signals) }}</b></span>
                <span>{{ passiveReasons[a.reason] || a.reason }}</span>
              </div>
              <p v-if="a.signals.explicit">top_p 由客户端指定，不参与判断。</p>
              <p v-if="a.signals.websocket">WS 只看 top_p，不检查安全缓冲。</p>
              <dl>
                <div><dt>账户</dt><dd>{{ accountNames.get(a.accountId) || a.accountId }}</dd></div>
                <div><dt>上游模型</dt><dd>{{ a.model }}</dd></div>
                <div><dt>观测时间</dt><dd class="tabular">{{ date(a.at) }}</dd></div>
                <div><dt>请求 ID</dt><dd class="mono selectable">{{ a.requestId }}</dd></div>
              </dl>
              <div class="actions">
                <template v-if="resetting===a.requestId">
                  <span>同时清零该账户的请求数并清除尚未排队的命中。</span>
                  <ZButton size="small" :disabled="refreshing" @click="resetting=''">取消</ZButton>
                  <ZButton size="small" :disabled="refreshing" @click="refreshPassive(a)">确认清除观测</ZButton>
                </template>
                <ZButton v-else size="small" variant="text" :disabled="refreshing" @click="resetting=a.requestId">清除这条观测</ZButton>
              </div>
            </div>
          </div>
        </div>
      </article>
    </div>
    <div v-if="filtered.length" class="list-footer">
      <ZPagination v-model:current-page="page" v-model:page-size="size" :total="filtered.length" :page-sizes="[10,20,50,100]" />
    </div>
  </section>
</template>

<style scoped>
.monitor { container-type:inline-size; }
.panel-head { margin:0 0 8px; align-items:center; }
.panel-title { flex:1 1 auto; align-items:center; }
.caption { font-size:13px; color:var(--label-2); }
.panel-icon { background:var(--accent); color:var(--on-accent); }
.tools,.facts,.actions,.signal { display:flex; align-items:center; flex-wrap:wrap; gap:10px; }
.tools { justify-content:space-between; margin:16px 0; }
.tools .nav-tab { padding-inline:14px; }
.nav-tab b { color:var(--label-3); font-size:12px; font-weight:500; }
.active b { color:var(--accent-text); }
.search { width:min(100%,320px); }
.empty { display:grid; justify-items:center; gap:12px; padding:56px 8px; color:var(--label-2); text-align:center; }
.empty svg { color:var(--label-3); }
.records { animation:view-in var(--dur-pop) var(--ease-out); }
.line { display:grid; grid-template-columns:minmax(0,1.4fr) minmax(0,1fr) 160px 56px 132px 72px 16px; align-items:center; gap:12px; padding:0 12px; }
.captions { font-size:12px; color:var(--label-3); background:var(--surface-fill); border-radius:var(--radius-control); min-height:34px; }
article + article:not(.opened) .row { box-shadow:inset 0 1px var(--separator); }
article { transition:background var(--dur-pop) var(--ease-out); }
article.opened { border-radius:var(--radius-md); background:var(--surface-fill); }
.row { width:100%; min-height:52px; text-align:left; cursor:pointer; border:0; color:var(--label); background:none; font-size:13px; border-radius:var(--radius-control); transition:background var(--dur-hover) var(--ease-out); }
@media(hover:hover) { .row:hover { background:var(--fill-1); } }
.row:active { background:var(--fill-2); }
.row strong,.model { overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
.row strong { font-weight:550; }
.model,time,.details { color:var(--label-2); }
.request-count { display:flex; align-items:baseline; flex-wrap:wrap; gap:0 3px; color:var(--label-3); font-size:12px; }
.request-count span { color:var(--label-2); font-weight:550; }
.request-count .normal { color:var(--green-text); }
.request-count .abnormal { color:var(--red-text); }
time { font-size:12px; }
.pill { justify-self:start; }
.arrow { color:var(--label-3); transition:transform var(--dur-spring) var(--spring-snappy); }
.opened .arrow { transform:rotate(90deg); color:var(--accent-text); }
.drawer { display:grid; grid-template-rows:0fr; opacity:0; transition:grid-template-rows var(--dur-spring) var(--spring-smooth), opacity var(--dur-pop) var(--ease-out); }
.opened .drawer { grid-template-rows:1fr; opacity:1; }
.clip { min-height:0; overflow:hidden; }
.details { display:grid; gap:8px; padding:2px 12px 12px; font-size:13px; overflow-wrap:anywhere; }
.signal { padding:5px 9px; border-radius:var(--radius-control); background:var(--surface); gap:6px; font-size:12px; }
.signal svg,.signal b { color:var(--accent-text); }
.details p,dt { color:var(--label-3); font-size:12px; }
dl { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:6px 20px; }
dl div { display:grid; grid-template-columns:60px minmax(0,1fr); align-items:baseline; }
.actions { justify-content:flex-end; color:var(--orange-text); font-size:12px; }
@container (min-width:1020px) {
  .line { grid-template-columns:minmax(0,1.4fr) minmax(0,1fr) 160px 56px 76px 110px 132px 72px 16px; }
  .preview { white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
}
@container (width < 1020px) { .preview { display:none; } }
@container (max-width:740px) {
  .tools > * { width:100%; flex:auto; }
  .tools .nav-tab { padding-inline:0; gap:4px; }
  .captions { display:none; }
  .line { grid-template-columns:minmax(0,1fr) auto 16px; grid-template-areas:"account result arrow" "model model arrow" "counts protocol arrow" "time time arrow"; padding:12px 8px; gap:5px 8px; }
  .request-count { grid-area:counts; }
  .request-count::before { content:"请求数"; font-size:12px; margin-right:2px; }
  .row strong { grid-area:account; font-size:14px; }
  .model { grid-area:model; }
  .protocol { grid-area:protocol; }
  .result { grid-area:result; }
  .arrow { grid-area:arrow; }
  time { grid-area:time; color:var(--label-3); }
  dl { grid-template-columns:minmax(0,1fr); }
  .facts { gap:6px; }
  .details { padding-inline:8px; }
}
@container (max-width:350px) {
  .request-count::before { display:none; }
  .tools .nav-tab { flex-direction:column; gap:0; line-height:1.35; height:44px; }
}
@media(prefers-reduced-motion:reduce) {
  .drawer,.arrow { transition:none; }
  .records { animation:none; }
}
</style>
