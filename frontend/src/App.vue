<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { Activity, CalendarClock, ChevronRight, CircleAlert, CircleCheck, History, ListChecks, LoaderCircle, Play, Radio, RefreshCw, RotateCcw, ScrollText, Search, SearchX, Settings2, ShieldAlert, Square, TriangleAlert, Users, Zap } from '@lucide/vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZInput } from '@codex-proxy/ui/input'
import { ZSelect } from '@codex-proxy/ui/select'
import { ZCheckbox } from '@codex-proxy/ui/checkbox'
import { ZTable, type TableColumn, type TableSort } from '@codex-proxy/ui/table'
import { ZPagination } from '@codex-proxy/ui/pagination'
import ViewportDialog from './components/ViewportDialog.vue'
import Observations from './components/Observations.vue'
import { ZEmpty } from '@codex-proxy/ui/empty'
import { planLabel, planStyle } from './plans'
import { normalGroups } from './schedules'
import Settings from './components/Settings.vue'
import TriggerDetails from './components/TriggerDetails.vue'
import ToastRegion from './components/ToastRegion.vue'
import { type AccountCursor, HostTimeout, api, active, date, percent, status, statusLabels, verdict } from './api'
import { createRequestId } from './request-id'
import { useVisibleArea } from './visible-area'
import { detectionMethodLabels, detectionMethodsOf, detectionModel, usesDetectionMethod } from './types'
import type { Account, AudioSignal, Banks, Config, DetectionConfig, ErrorTrigger, Group, Job, Report, ScheduleStates, TriggerCode } from './types'

type Tone = 'success' | 'danger' | 'warning' | 'info' | 'primary' | 'neutral'
type Diagnostics = NonNullable<Report['attempts'][number]['diagnostics']>

const tab = ref('accounts'), busy = ref(false), error = ref(''), notice = ref('')
const configLoading = ref(false), configError = ref('')
const accountsLoading = ref(false), accountsReady = ref(false), accountsError = ref('')
const progressError = ref('')
// Which action is running, so only the control that started it shows a spinner.
const pending = ref(''), scrolled = ref(false)
const tabs = [{ key:'accounts', label:'账户检测', icon:Users }, { key:'settings', label:'参数配置', icon:Settings2 }, { key:'history', label:'检测历史', icon:History }, { key:'observations', label:'请求观测', icon:Radio }]
const tabIndex = computed(() => Math.max(0, tabs.findIndex(t => t.key === tab.value)))
const accounts = ref<Account[]>([]), jobs = ref<Job[]>([]), config = ref<Config>(), banks = ref<Banks>()
const allGroups = ref<Group[]>([])
const settingsSection = ref('request')
// Saving remounts the settings form. Keep the user's disclosure state.
const fingerprintOpen = ref(false)
const generalOpen = ref(false)
const keys = ref<{ id:string; name:string }[]>([]), revision = ref(0), settingsKey = ref(0), nextDue = ref<number|null>(null), scheduleError = ref<string|null>(null)
const errorTrigger = ref<ErrorTrigger>()
const lastHit = ref<ErrorTrigger>()
const hitOpen = ref(false)
const timeOfDay = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
const hitField = computed(() => {
  const code = errorTrigger.value?.matchedCode
  if (typeof code === 'number') return 'HTTP ' + code
  return code?.replace(/^(HTTP|WebSocket|WS) · /, '').replace(/ 命中$/, '') || '—'
})
function showLastHit() {
  if (!errorTrigger.value?.matchedAt) return
  lastHit.value = { ...errorTrigger.value }
  hitOpen.value = true
}
const search = ref(''), plan = ref(''), state = ref(''), group = ref(''), resultFilter = ref(''), page = ref(1), pageSize = ref(100), selected = ref<string[]>([])
const queueOnly = ref(false)
const resultOptions = [{value:'',label:'全部检测结果'},{value:'degraded',label:'降智'},{value:'no_match',label:'未降智'},{value:'other',label:'其他'}]
const resultCategory = (job?: Job) => job?.status === 'completed' && ['degraded','no_match'].includes(job.verdict) ? job.verdict : 'other'
const scheduleStates = ref<ScheduleStates>({})
const historyPlan = ref('')
const historyPlans = computed(() => {
  const names = new Map<string,string>()
  for (const job of jobs.value) if (job.plan && !names.has(job.plan.id)) names.set(job.plan.id,job.plan.name)
  return [{value:'',label:'全部定时计划'}, ...Array.from(names, ([value,label]) => ({value,label}))]
})
const historySearch = ref(''), historyVerdict = ref(''), historyPage = ref(1), historySize = ref(20), historySelected = ref<string[]>([])
const report = ref<Report>(), reportOpen = ref(false), roundIndex = ref(0), showAllModels = ref(false)
const confirmIds = ref<string[]>([]), confirmOpen = ref(false), muteTouched = ref(false)
const deleteIds = ref<string[]>([]), deleteOpen = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined, clockTimer: ReturnType<typeof setInterval> | undefined
let disposed = false, failures = 0, progressRevision: string | undefined
let progressEpoch = 0, pollingEpoch: number | undefined, accountsEpoch = 0
const clock = ref(Date.now())
const requestIds = new Map<string,string>()
const plans = computed(() => [{ value:'',label:'全部订阅' }, ...Array.from(new Set(accounts.value.map(a => a.planType || 'unknown'))).sort().map(p => ({ value:p,label:p }))])
const groups = computed(() => [{ value:'',label:'全部分组' }, {value:'__ungrouped__',label:'未分组'}, ...Array.from(new Map(accounts.value.flatMap(a => a.groups).map(g => [g.id,g])).values()).map(g => ({value:g.id,label:g.name}))])
const statuses = computed(() => [{value:'',label:'全部账户状态'},{value:'disabled',label:'已停用'},...Array.from(new Set(accounts.value.map(a => a.status))).map(s => ({ value:s,label:statusLabels[s] || s }))])
const accountTone = (a: Account): Tone => !a.enabled ? 'neutral' : ({ normal:'success', error:'danger', quota_paused:'warning', quota_exhausted:'warning', rate_limited:'warning' } as Record<string,Tone>)[a.status] || 'info'
const duties: Record<string,string> = { onDuty:'当班', offDuty:'非当班', quotaReached:'班次达限' }
const dutyFilter = ref('')
const dutyOptions = [{value:'',label:'全部排班'}, ...Object.entries(duties).map(([value,label])=>({value,label})), {value:'none',label:'无排班信息'}]
const dutyAllowed = (a: Account) => a.scheduleDuty !== 'offDuty' && a.scheduleDuty !== 'quotaReached'
const accountJobs = computed(() => {
  const result = new Map<string,Job[]>()
  for (const job of jobs.value) {
    const rows = result.get(job.accountId)
    if (rows) rows.push(job)
    else result.set(job.accountId, [job])
  }
  return result
})
const jobOf = (a: Account) => accountJobs.value.get(a.id)?.[0]
const conclusion = (a: Account) => {
  const job = jobOf(a)
  return job && active(job) ? accountJobs.value.get(a.id)?.find(j=>resultCategory(j)!=='other') : job
}
const trend = (a: Account) => accountJobs.value.get(a.id)?.filter(j=>!active(j)).slice(0,10).reverse() ?? []
const trendTitle = (job: Job) => date(job.finishedAt || job.createdAt) + ' · ' + verdict(shownVerdict(job))
const canDetect = (a: Account) => !!config.value && dutyAllowed(a) && a.enabled && a.supported && !processingAccounts.value.has(a.id)
const filtered = computed(() => accounts.value.filter(a => {
  const j = conclusion(a)
  return (!plan.value || (a.planType || 'unknown') === plan.value)
    && (!dutyFilter.value || (a.scheduleDuty || 'none') === dutyFilter.value)
    && (!state.value || (state.value === 'disabled' ? !a.enabled : a.enabled && a.status === state.value))
    && (!group.value || (group.value === '__ungrouped__' ? !a.groups.length : a.groups.some(g => g.id === group.value)))
    && (!search.value.trim() || `${a.name} ${a.email || ''} ${a.id}`.toLowerCase().includes(search.value.trim().toLowerCase()))
    && (!queueOnly.value || accountJobs.value.get(a.id)?.some(active))
    && (!resultFilter.value || (a.supported ? resultCategory(j) : 'other') === resultFilter.value)
}))
const accountSort = ref<TableSort>()
const collator = new Intl.Collator('zh-CN', { numeric: true, sensitivity: 'base' })
const statusOrder = ['normal', 'rate_limited', 'quota_exhausted', 'quota_paused', 'error']
function accountSortValue(a: Account, key: string) {
  switch (key) {
    case 'identity': return a.name || a.email || a.id
    case 'plan': return planLabel(a.planType)
    case 'groups': return a.groups.map(g => g.name).sort(collator.compare).join('、')
    case 'status': return !a.enabled ? 6 : statusOrder.includes(a.status) ? statusOrder.indexOf(a.status) : 5
    case 'time': return jobOf(a)?.finishedAt || jobOf(a)?.createdAt || 0
    case 'result': {
      const job = jobOf(a)
      return !a.supported ? '暂不支持' : job ? verdict(shownVerdict(job)) : '尚未检测'
    }
    default: return ''
  }
}
const sortedAccounts = computed(() => {
  const sort = accountSort.value
  if (!sort) return filtered.value
  const direction = sort.direction === 'asc' ? 1 : -1
  return filtered.value.map(row => ({ row, value: accountSortValue(row, sort.key) }))
    .sort((a,b) => direction * collator.compare(String(a.value), String(b.value)))
    .map(item => item.row)
})
const visible = computed(() => sortedAccounts.value.slice((page.value-1)*pageSize.value,page.value*pageSize.value))
// Fixed destinations are shared. Original memberships belong to each account.
const manualOriginal = computed(() => !!config.value?.manualRestoreOriginal)
const normalTargets = computed(() => config.value ? normalGroups(config.value) : [])
const degradedTargets = computed(() => config.value?.targetGroupId ? [config.value.targetGroupId] : [])
const canSelect = (a: Account) => canDetect(a) || (a.supported && !processingAccounts.value.has(a.id) && !!(manualOriginal.value || normalTargets.value.length || degradedTargets.value.length))
const pageCandidates = computed(() => visible.value.filter(canSelect))
const selectedAccounts = computed(() => {
  const ids = new Set(selected.value)
  return accounts.value.filter(a => ids.has(a.id))
})
const chosen = computed(() => selectedAccounts.value.filter(canDetect))
const allPage = computed(() => pageCandidates.value.length > 0 && pageCandidates.value.every(a => selected.value.includes(a.id)))
const activeJobs = computed(() => jobs.value.filter(j => active(j)).length)
const manualJobs = computed(() => jobs.value.filter(j => j.source === 'manual' && active(j)).length)
const scheduledJobs = computed(() => jobs.value.filter(j => j.source === 'schedule' && active(j)).length)
const passiveJobs = computed(() => jobs.value.filter(j => j.source === 'passive' && active(j)).length)
const triggeredJobs = computed(() => jobs.value.filter(j => j.source === 'error_code' && active(j)).length)
const runningJobs = computed(() => jobs.value.filter(j => j.status === 'running').length)
const queueBreakdown = computed(() => [['手动', manualJobs.value], ['定时', scheduledJobs.value], ['日志触发', triggeredJobs.value], ['被动触发', passiveJobs.value]].filter(([, n]) => n).map(([label, n]) => `${label} ${n}`).join(' · '))
const detectable = computed(() => accounts.value.filter(a => dutyAllowed(a) && a.enabled && a.supported).length)
const disabledCount = computed(() => accounts.value.filter(a => !a.enabled).length)
const degradedCount = computed(() => accounts.value.filter(a => a.supported && resultCategory(conclusion(a)) === 'degraded').length)
const noMatchCount = computed(() => accounts.value.filter(a => a.supported && resultCategory(conclusion(a)) === 'no_match').length)
const untestedCount = computed(() => accounts.value.filter(a => a.supported && !jobOf(a)).length)
const listMode = computed(() => queueOnly.value ? 'queue' : resultFilter.value === 'degraded' ? 'degraded' : resultFilter.value ? '' : 'all')
const filtersActive = computed(() => !!(search.value.trim() || dutyFilter.value || plan.value || state.value || group.value || resultFilter.value || queueOnly.value))
function clearFilters() { dutyFilter.value=''; search.value=''; plan.value=''; state.value=''; group.value=''; resultFilter.value=''; queueOnly.value=false }
const historyFiltersActive = computed(() => !!(historySearch.value.trim() || historyVerdict.value || historyPlan.value))
function clearHistoryFilters() { historySearch.value=''; historyVerdict.value=''; historyPlan.value='' }
const firstLoad = computed(() => accountsLoading.value && !accountsReady.value && !accounts.value.length)
const enabledPlans = computed(() => config.value?.schedules?.filter(p => p.schedule.enabled) ?? [])
const firstPlan = computed(() => enabledPlans.value.find(p => scheduleStates.value[p.id]?.nextDue === nextDue.value) ?? enabledPlans.value[0])
const autoEnabled = computed(() => !!enabledPlans.value.length || !!config.value?.schedule.enabled)
const autoPeriod = computed(() => {
  if (enabledPlans.value.length > 1) return `${enabledPlans.value.length} / ${config.value?.schedules?.length} 个计划启用`
  const s = firstPlan.value?.schedule ?? config.value?.schedule
  if (!s?.enabled) return '已关闭'
  if (s.kind === 'daily') return `每日 ${s.time}`
  const m = s.intervalMinutes
  if (m < 60) return `每 ${m} 分钟`
  if (m % 60 === 0) return `每 ${m / 60} 小时`
  return `每 ${Math.floor(m / 60)} 小时 ${m % 60} 分`
})
const autoTitle = computed(() => {
  const s = firstPlan.value?.schedule ?? config.value?.schedule
  if (!s?.enabled) return '定时检测已关闭，可在参数配置中开启'
  return s.kind === 'daily' ? `定时检测：每日 ${s.time}（${s.timezone}）` : `定时检测：每 ${s.intervalMinutes} 分钟`
})
const pad = (n: number) => String(n).padStart(2, '0')
const dayStart = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
function shortWhen(value: number) {
  const at = new Date(value), now = new Date(clock.value)
  const time = `${pad(at.getHours())}:${pad(at.getMinutes())}`
  const days = Math.round((dayStart(at) - dayStart(now)) / 86_400_000)
  if (days === 0) return time
  if (days === 1) return `明天 ${time}`
  return `${at.getMonth() + 1}月${at.getDate()}日 ${time}`
}
/** Compact past timestamp for dense lists; the full value goes into a tooltip. */
function when(value?: number | null) {
  if (!value) return '—'
  const diff = clock.value - value
  if (diff >= 0 && diff < 45_000) return '刚刚'
  if (diff >= 0 && diff < 3_600_000) return `${Math.max(1, Math.round(diff / 60_000))} 分钟前`
  const at = new Date(value), now = new Date(clock.value)
  const time = `${pad(at.getHours())}:${pad(at.getMinutes())}`
  const days = Math.round((dayStart(now) - dayStart(at)) / 86_400_000)
  if (days === 0) return `今天 ${time}`
  if (days === 1) return `昨天 ${time}`
  if (at.getFullYear() === now.getFullYear()) return `${at.getMonth() + 1}月${at.getDate()}日 ${time}`
  return `${at.getFullYear()}/${at.getMonth() + 1}/${at.getDate()}`
}
const nextRun = computed(() => autoEnabled.value ? nextDue.value : null)
const runWhen = computed(() => nextRun.value == null ? '—' : nextRun.value <= clock.value + 2000 ? '现在' : shortWhen(nextRun.value))
const triggerTone = computed<Tone>(() => !errorTrigger.value?.enabled ? 'neutral' : errorTrigger.value.error ? 'warning' : 'success')

const isActive = (s: string) => ['queued','running'].includes(s)
const shownVerdict = (j: Job | Report) => isActive(j.status) || j.status !== 'completed' ? j.status : j.verdict
const verdictTone = (v: string): Tone => ({ degraded:'danger', suspected:'warning', low_confidence:'warning', inconclusive:'neutral', no_match:'success', queued:'info', running:'primary', failed:'warning', interrupted:'warning', cancelled:'neutral' } as Record<string,Tone>)[v] || 'neutral'
const sourceLabel = (source?: string, code?: TriggerCode | null, name?: string) => source === 'schedule' ? (name ? '定时 · '+name : '定时') : source === 'passive' ? '被动触发' : source === 'error_code' ? `日志触发${code ? ` ${code}` : ''}` : '手动'
const degradedModels = computed(() => new Set(config.value?.degradedModels ?? []))

const history = computed(() => jobs.value.filter(j => (!historyPlan.value || j.plan?.id === historyPlan.value) && (!historySearch.value || `${j.accountName} ${j.accountId}`.toLowerCase().includes(historySearch.value.toLowerCase())) && (!historyVerdict.value || resultCategory(j) === historyVerdict.value)))
const historyCounts = computed(() => { const c: Record<string, number> = { degraded:0, no_match:0, other:0 }; for (const j of jobs.value) { const k = resultCategory(j); c[k] = (c[k] ?? 0) + 1 } return c })
const historyDeletable = (j: Job) => !active(j) && !['pending','attempting'].includes(j.disableState) && !['pending','attempting'].includes(j.groupState)
const historyCandidates = computed(() => history.value.filter(historyDeletable))
const selectedHistory = computed(() => jobs.value.filter(j => historySelected.value.includes(j.id) && historyDeletable(j)))
const allHistory = computed(() => historyCandidates.value.length > 0 && historyCandidates.value.every(j => historySelected.value.includes(j.id)))
const visibleHistory = computed(() => history.value.slice((historyPage.value-1)*historySize.value,historyPage.value*historySize.value))
const currentRound = computed(() => report.value?.rounds[roundIndex.value])
watch([search,plan,dutyFilter,state,group,resultFilter,queueOnly,pageSize,accountSort], () => { page.value=1 })
watch([historySearch,historyVerdict,historyPlan,historySize], () => { historyPage.value=1 })
watch(filtered, a => { page.value=Math.min(page.value,Math.max(1,Math.ceil(a.length/pageSize.value))) })
watch(history, a => { historyPage.value=Math.min(historyPage.value,Math.max(1,Math.ceil(a.length/historySize.value))) })
watch(() => report.value?.id, () => { showAllModels.value=false })

const columns: TableColumn<Account>[] = [{key:'select',label:'',kind:'selection',width:48},{key:'identity',label:'账户',sortable:true,kind:'identity',minWidth:280},{key:'plan',label:'订阅',sortable:true,kind:'custom',width:84},{key:'groups',label:'分组',sortable:true,kind:'custom',minWidth:170},{key:'status',label:'账户状态',sortable:true,kind:'custom',width:112},{key:'result',label:'检测结果',sortable:true,kind:'custom',minWidth:240},{key:'time',label:'检测时间',sortable:true,kind:'custom',width:196},{key:'actions',label:'操作',kind:'actions',width:276}]
const mobileSortOptions = [{value:'',label:'默认排序'}, ...columns.filter(c => c.sortable).flatMap(c => [
  { value:c.key, label:c.label + '升序' }, { value:'-' + c.key, label:c.label + '降序' },
])]
const mobileSort = computed({
  get: () => accountSort.value ? (accountSort.value.direction === 'desc' ? '-' : '') + accountSort.value.key : '',
  set: (key: string) => { accountSort.value = key ? {key:key.replace(/^-/, ''), direction:key.startsWith('-') ? 'desc' : 'asc'} : undefined },
})
const historyColumns: TableColumn<Job>[] = [{key:'select',label:'',kind:'selection',width:48},{key:'account',label:'账户',kind:'identity',minWidth:230},{key:'result',label:'结论',kind:'custom',minWidth:240},{key:'model',label:'最高候选',kind:'custom',minWidth:200},{key:'createdAt',label:'检测时间',kind:'custom',width:196},{key:'actions',label:'操作',kind:'actions',width:132}]

function selectOne(id:string,checked:boolean) { selected.value=checked ? Array.from(new Set([...selected.value,id])) : selected.value.filter(x => x !== id) }
function selectPage(checked:boolean) { const ids=pageCandidates.value.map(a => a.id); selected.value=checked ? Array.from(new Set([...selected.value,...ids])) : selected.value.filter(id => !ids.includes(id)) }
function selectHistoryOne(id:string,checked:boolean) { historySelected.value=checked ? Array.from(new Set([...historySelected.value,id])) : historySelected.value.filter(x => x !== id) }
function selectHistoryAll(checked:boolean) { const ids=historyCandidates.value.map(j => j.id); historySelected.value=checked ? Array.from(new Set([...historySelected.value,...ids])) : historySelected.value.filter(id => !ids.includes(id)) }
// 旧的轮询可能还在分页，不能让它覆盖新配置对应的任务和计划。
function invalidateProgress() {
  progressEpoch++
  progressRevision = undefined
  failures = 0
  progressError.value = ''
}
async function refreshJobs() {
  const r = await api.jobs()
  invalidateProgress()
  jobs.value = r.jobs
  banks.value = r.banks
  scheduleStates.value = r.scheduleStates ?? {}
  nextDue.value = r.nextDue
  scheduleError.value = r.scheduleError
  errorTrigger.value = r.errorTrigger ?? errorTrigger.value
}
function byteSize(bytes: number) {
  return bytes < 100 ? `${bytes} B` : `${(bytes/1024).toFixed(1)} KB`
}
function progressText(j: Job | Report) {
  const p=j.progress
  if (j.status==='queued' && !p) return `${j.message} · 已排队 ${Math.max(0,Math.floor((clock.value-(j.createdAt ?? clock.value))/1000))} 秒`
  if (!p || !active(j as Job)) return j.message
  const labels: Record<string,string>={preparing:'正在准备挑战',requesting:'正在发送请求',waiting_response:'等待模型响应',receiving:'正在接收回答',waiting_validation:'已保存回答，等待校验',validating:'正在校验样本',waiting_score:'已获得有效样本，等待评分',scoring:'正在分析结果',waiting_retry:'等待重试',waiting_retest:'等待复测',cancelling:'正在取消检测',waiting_request:'本次调用剩余时间不足，等待下一次执行',next_challenge:j.message}
  const remaining=p.detail.nextAt ? Math.max(0,Math.ceil((p.detail.nextAt-clock.value)/1000)) : 0
  const attemptLimit='config' in j ? j.config.failureRetries+1 : j.attemptLimit ?? 5
  if (p.stage==='waiting_retry' || p.stage==='waiting_retest') {
    const overdue=Math.max(0,Math.floor((clock.value-(p.detail.nextAt ?? clock.value))/1000))
    return `${j.message || labels[p.stage]}${j.roundAttempts ? `（本轮已尝试 ${j.roundAttempts}/${attemptLimit} 次）` : ''} · ${remaining>0 ? `${remaining} 秒后可执行` : `已到执行时间，排队 ${overdue} 秒`}`
  }
  const stale=Math.max(0,Math.floor((clock.value-(p.updatedAt || p.stageStartedAt))/1000))
  if (p.stage==='receiving' && stale>=8) return `进度已过期（${stale} 秒未更新），等待后台恢复`
  if (stale>=90) return `进度长时间未更新（${stale} 秒），等待后台恢复`
  const elapsed=Math.max(0,Math.floor((clock.value-p.stageStartedAt)/1000))
  const d=p.detail
  const traffic=d.outputBytes != null ? ` · 正文 ${byteSize(d.outputBytes)}` : d.receivedBytes ? ` · 流数据 ${byteSize(d.receivedBytes)}` : ''
  return `${labels[p.stage] || j.message} · ${elapsed} 秒${traffic}`
}
/** Secondary line under a verdict: live progress, failures and follow-up
    actions. Parts that only restate the verdict are dropped. */
const verdictLabels = new Set(['degraded','suspected','low_confidence','inconclusive','no_match','queued','running','failed','interrupted','cancelled','completed'].flatMap(v => [verdict(v), `已${verdict(v)}`]))
function detailText(j: Job | Report) {
  const running = isActive(j.status)
  const message = running ? progressText(j) : (j.message || '').split('；').map(s => s.trim()).filter(s => s && !verdictLabels.has(s)).join('；')
  if (j.status !== 'failed' && (!running || (j.progress && j.progress.stage !== 'waiting_retry'))) return message
  const failure = 'attempts' in j
    ? (j.progress || !running ? j.attempts.at(-1)?.diagnostics?.failure : jobs.value.find(job => job.id === j.id)?.failure)
    : j.failure
  const code = failure?.code ?? failure?.httpStatus
  const reason = code != null ? `错误码 · ${code}` : failure?.classification ? `失败分类 · ${failure.classification}` : ''
  return [reason, message].filter(Boolean).join('；')
}
// A check that failed says nothing about degradation, so it stays out of red.
const detailClass = (j: Job | Report) => j.status === 'failed' ? 'text-warning' : /失败/.test(j.message || '') ? 'text-danger' : ''
function diagText(d: Diagnostics) {
  return `耗时 ${(d.elapsedMs/1000).toFixed(1)} 秒${d.outputBytes != null ? ` · 正文 ${byteSize(d.outputBytes)}` : ''} · 流数据 ${byteSize(d.receivedBytes)}${d.budgetMs != null ? ` · 本次请求窗口 ${(d.budgetMs/1000).toFixed(1)} 秒` : ''}`
}
function retryWait(ms: number) {
  const seconds = Math.ceil(ms / 1000)
  const minutes = Math.floor(seconds / 60)
  const remainder = seconds % 60
  return minutes ? `${minutes} 分钟${remainder ? ` ${remainder} 秒` : ''}` : `${seconds} 秒`
}

const reportTop = computed(() => {
  const s = report.value?.rounds.slice().reverse().find(round => round.score != null)?.score
  if (!s) return undefined
  return { model: s.prediction, label: s.results.find(r => r.model === s.prediction)?.label || s.prediction, probability: s.probability }
})
const thresholdShown = computed(() => { const p = report.value?.config?.degradedPercent ?? 0; return p > 0 && p < 100 })
const reportDegraded = computed(() => new Set(report.value?.config?.degradedModels ?? []))
const sortedResults = computed(() => [...(currentRound.value?.score?.results ?? [])].sort((a, b) => (b.probability ?? b.score ?? 0) - (a.probability ?? a.score ?? 0)))
// Ranking-only rounds have no probability: scale the bar by ranking score relative to the top candidate.
const barWidth = (r: { probability: number | null; score?: number }) => {
  if (r.probability != null) return r.probability * 100
  const scores = sortedResults.value.map(x => x.score ?? 0), max = Math.max(...scores), min = Math.min(...scores)
  return max > min ? ((r.score ?? 0) - min) / (max - min) * 100 : 0
}
const rankingOnly = computed(() => currentRound.value?.score != null && currentRound.value.score.probability == null)
const TOP_MODELS = 8
const shownResults = computed(() => showAllModels.value ? sortedResults.value : sortedResults.value.filter((r, i) => i < TOP_MODELS || reportDegraded.value.has(r.model)))
const hiddenModels = computed(() => sortedResults.value.length - sortedResults.value.filter((r, i) => i < TOP_MODELS || reportDegraded.value.has(r.model)).length)
const audioLabels: Record<AudioSignal, string> = {
  unsupported: '模型明确拒绝音频输入，计入降智确认轮数。',
  too_short: '上游返回 audio_too_short（音频太短），判为未降智。',
  accepted: '上游完整回复 AUDIO，判为未降智。',
  not_detected: '模型回复 NONE，未识别到音频附件。计入降智确认轮数。',
}
const roundMethod = computed(() => currentRound.value?.method ?? report.value?.config.detectionMethod)
const methodNames = (c: DetectionConfig | undefined) => detectionMethodsOf(c).map(method => detectionMethodLabels[method]).join(' → ')
const checkModels = (c: DetectionConfig) => {
  const methods = new Set(detectionMethodsOf(c))
  if (c.confirmationMethod) methods.add(c.confirmationMethod)
  const models = [...methods].map(method => detectionModel(c, method))
  if (new Set(models).size === 1) return models[0]
  return [...methods].map(method => `${detectionMethodLabels[method]} · ${detectionModel(c, method)}`).join('，')
}
const snapshot = computed(() => {
  const r = report.value, c = r?.config
  if (!r || !c) return []
  const planRows = r.plan ? [
    ['定时计划', r.plan.name], ['计量 Key', c.keyId], ['并行上限', c.maxConcurrency],
    ['确认降智后停用', c.autoDisable?'是':'否'], ['降智移组',c.autoMoveGroup?groupName(c.targetGroupId):'关闭'],
  ] : []
  const common = [
    ...planRows,
    ['检测前移组', c.moveBeforeDetection ? groupName(c.pendingGroupId) : '关闭'],
    ['未降智自动移回', c.autoRestore || r.plan?.autoRestore ? restoreLabel(c, r.originalGroupIds) : '关闭'],
    ['检测顺序', methodNames(c)], ['确认复检', c.confirmationMethod ? detectionMethodLabels[c.confirmationMethod] : '不要求'],
    ['请求模型', checkModels(c)],
    ['连续确认轮数', `${c.confirmationRounds} 轮`], ['失败后重试', `${c.failureRetries} 次`], ['复测与重试间隔', `${c.retryDelaySeconds} 秒`],
    ['单次请求超时', `${c.timeoutSeconds} 秒`], ['上游账户认证失效且重试耗尽后', c.requestRejectedAction === 'disable' ? '停止账户调度' : '保留调度'],
  ] as [string, string | number][]
  if (usesDetectionMethod(c, 'audio')) {
    common.push(['音频样本', 'demo.wav · 10 ms'])
  }
  if (!usesDetectionMethod(c, 'fingerprint')) return common
  return [
    ...common,
    ['指纹推理强度', c.reasoningEffort || '默认'], ['温度', c.temperature ?? '默认'], ['最大输出', `${c.maxOutputTokens} tokens`],
    ['降智判定阈值', `${c.degradedPercent}%`], ['低置信度阈值', `${c.lowConfidencePercent}%`],
    ['低置信度复测', `${c.lowConfidenceRetries} 次`], ['每轮挑战数', `${c.challengesPerRound ?? 1} 个`], ['判定规则', c.degradeRule === 'target_mismatch' ? '与目标模型不匹配' : '出现降级模型'], ['降智模型', c.degradedModels?.join('、') || '—'], ['检测器版本', r.bankCommit?.slice(0,12) || '—'], ['lm-detector 提交', r.engineCommit?.slice(0,12) || '—'],
  ] as [string, string | number][]
})
const confirmAccounts = computed(() => confirmIds.value.map(id => accounts.value.find(a => a.id === id)).map(a => a ? a.email || a.name : ''))
const keyName = computed(() => keys.value.find(k => k.id === config.value?.keyId)?.name || config.value?.keyId || '—')

// A separate POST owns the model streams. Never block submit, progress or
// cancellation on it. CPR maintenance remains available without an open page.
let dispatching=false, dispatchAfter=0
async function dispatchQueue() {
  if (disposed || dispatching || Date.now()<dispatchAfter) return
  dispatching=true
  try {
    await api.dispatch()
  } catch (e) {
    dispatchAfter=Date.now()+10000
    if (!disposed) error.value=`即时调度未完成，后台将检查队列。${(e as Error).message}`
  } finally {
    dispatching=false
  }
}

async function refreshProgress(epoch: number) {
  const r=await api.progress(progressRevision)
  if (disposed || epoch !== progressEpoch) return
  progressRevision=r.revision; scheduleStates.value=r.scheduleStates??{}; nextDue.value=r.nextDue; scheduleError.value=r.scheduleError; errorTrigger.value=r.errorTrigger ?? errorTrigger.value
  if (r.dispatchReady) void dispatchQueue()
  if (!r.changed || !r.jobs) return
  const previousActions=new Map(jobs.value.map(j=>[j.id,j]))
  if (r.delta) {
    const changes = new Map(r.jobs.map(j=>[j.id,j]))
    jobs.value = jobs.value.map(j=>changes.get(j.id) ?? j)
  } else jobs.value=r.jobs
  if (r.jobs.some(j=>{
    const prev=previousActions.get(j.id)
    return (j.triggerGroupVerified && !prev?.triggerGroupVerified)
      || (j.disableState==='disabled' && prev?.disableState!==j.disableState)
      || (j.groupState==='moved' && prev?.groupState!==j.groupState)
  })) void loadAccounts()
  const current=report.value
  if (reportOpen.value && current) {
    const job=r.jobs.find(j=>j.id===current.id)
    if (job && (job.attemptCount!==current.attempts.length || job.roundCount!==current.rounds.length || job.status!==current.status || job.disableState!==current.disableState || job.groupState!==current.groupState || job.triggerGroupVerified!==current.triggerGroupVerified)) {
      const updated=await api.report(current.id)
      if (!disposed && epoch === progressEpoch && reportOpen.value && report.value === current) {
        const followingLatest=roundIndex.value>=current.rounds.length-1
        report.value=updated
        if (followingLatest) roundIndex.value=Math.max(0,updated.rounds.length-1)
      }
    } else if (job && report.value?.id===current.id) {
      report.value={...current,progress:job.progress,message:job.message}
    }
  }
}
function schedulePoll(delay?: number) {
  if (timer) clearTimeout(timer)
  if (disposed || document.hidden || !config.value) return
  timer=setTimeout(poll,delay ?? (failures ? Math.min(30000,1000*2**failures) : (activeJobs.value || jobs.value.some(j=>[j.disableState,j.groupState].some(s=>['pending','attempting'].includes(s)))) ? 1000 : 10000))
}
async function poll() {
  if (disposed || document.hidden || pollingEpoch === progressEpoch) return
  const epoch = progressEpoch
  pollingEpoch = epoch
  try {
    await refreshProgress(epoch)
    if (epoch !== progressEpoch) return
    failures = 0
    progressError.value = ''
  } catch (e) {
    if (epoch !== progressEpoch) return
    failures++
    if (!progressRevision || failures >= 3) progressError.value = (e as Error).message
  } finally {
    if (pollingEpoch === epoch) {
      pollingEpoch = undefined
      schedulePoll(epoch === progressEpoch ? undefined : 0)
    }
  }
}
function visibilityChanged() { if (document.hidden) {if(timer) clearTimeout(timer)} else {clock.value=Date.now(); schedulePoll(0)} }

// 首屏、手动刷新、任务状态变化和移组核对都只允许最新一次读取更新页面。
const pausedSync = ref<AccountCursor>()
const syncedAt = ref<number>()
async function loadAccounts(mode: 'initial' | 'refresh' | 'verify' | 'resume' = 'refresh') {
  const epoch = ++accountsEpoch
  const current = () => !disposed && epoch === accountsEpoch
  const cursor: AccountCursor = mode === 'resume' && pausedSync.value
    ? pausedSync.value : { rows:[], offset:0, limit:50, sync:createRequestId(), refresh:mode !== 'initial' }
  pausedSync.value = undefined
  accountsLoading.value = true
  accountsError.value = ''
  try {
    const result = await api.accounts(cursor, rows => {
      if (!accountsReady.value && current()) accounts.value = rows
    }, current)
    if (current()) {
      accounts.value = result.accounts
      accountsReady.value = true
      syncedAt.value = result.syncedAt
    }
    return result.accounts
  } catch (e) {
    if (mode === 'verify') throw e
    if (current()) {
      if (e instanceof HostTimeout) pausedSync.value = cursor
      accountsError.value = (e as Error).message
    }
    return []
  } finally {
    if (current()) accountsLoading.value = false
  }
}
async function action(fn: () => Promise<void>, key = '') { if(busy.value) return; busy.value=true; pending.value=key; error.value=''; notice.value=''; try { await fn() } catch(e) { error.value=(e as Error).message } finally { busy.value=false; pending.value=''; schedulePoll(0) } }
async function loadConfig() {
  if (configLoading.value) return
  configLoading.value = true
  configError.value = ''
  try {
    const b = await api.bootstrap()
    invalidateProgress()
    config.value = b.config
    if (!b.configRevision) config.value.schedule.timezone = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
    revision.value = b.configRevision
    banks.value = b.banks
    keys.value = b.keys
    allGroups.value = b.groups
    jobs.value = b.jobs
    scheduleStates.value = b.scheduleStates ?? {}
    nextDue.value = b.nextDue
    scheduleError.value = b.scheduleError
    errorTrigger.value = b.errorTrigger
    settingsKey.value++
    schedulePoll(0)
  } catch (e) { configError.value = (e as Error).message }
  finally { configLoading.value = false }
}
async function openSubmit(ids:string[]) {
  if (busy.value) return
  if (config.value?.skipDetectConfirm) { confirmIds.value=ids; await submit(); return }
  confirmIds.value=ids; muteTouched.value=false; confirmOpen.value=true
}
async function toggleConfirm() {
  await action(async () => {
    const r=await api.save({...config.value!, skipDetectConfirm:!config.value!.skipDetectConfirm},revision.value)
    config.value=r.config; revision.value=r.revision; muteTouched.value=true
  }, 'mute-confirm')
}
async function submit() {
  await action(async () => {
    const signature=[...confirmIds.value].sort().join(',')
    let id=requestIds.get(signature)
    if (!id) { id=createRequestId(); requestIds.set(signature,id) }
    const {submitted} = await api.submit(confirmIds.value,id)
    const skipped = confirmIds.value.length - submitted.length
    requestIds.delete(signature)
    if (submitted.length) { dispatchAfter=0; void dispatchQueue() }
    confirmOpen.value=false
    selected.value=selected.value.filter(id => !confirmIds.value.includes(id))
    await refreshJobs()
    notice.value=skipped ? `已提交 ${submitted.length} 个账户，跳过 ${skipped} 个已有任务或排班不可用的账户。` : '检测任务已保存，已请求立即执行。'
  }, 'submit')
}
async function save(c: Config) {
  await action(async () => {
    const r = await api.save(c, revision.value)
    config.value = r.config
    revision.value = r.revision
    settingsKey.value++
    // action 结束即触发全量进度刷新，保存成功不依赖历史列表的分页结果。
    invalidateProgress()
    notice.value = '参数已保存。'
  }, 'save')
}
async function runPlan(id:string) {
  await action(async () => {
    const key='plan:'+id
    const request=requestIds.get(key) ?? createRequestId()
    requestIds.set(key,request)
    const state=await api.runPlan(id,revision.value,request)
    requestIds.delete(key)
    await refreshJobs()
    if(state.error) throw new Error(state.error)
    notice.value=`已提交 ${state.submitted} 个账户，跳过 ${state.busy} 个正在检测的账户。定时时间保持不变。`
    if(state.submitted){dispatchAfter=0; void dispatchQueue()}
  }, 'run:'+id)
}
async function downgrade() {
  await action(async () => {
    await api.downgrade(revision.value)
    await loadConfig()
    void loadAccounts()
    notice.value='已清理在线指纹库和定时计划，可切换到 2.2.1。'
  }, 'downgrade')
}
async function bank(operation:'check'|'apply'|'rollback'|'builtin') { await action(async () => { banks.value=await api.bank(operation); notice.value=operation==='check' ? (banks.value.update.error ? '' : banks.value.update.available ? '发现可用更新。' : '当前指纹库已是最新内容。') : '指纹库版本已切换，新任务将使用此版本。' }, 'bank:'+operation) }
async function openReport(id:string) { await action(async () => { const next=await api.report(id); report.value=next; roundIndex.value=0; reportOpen.value=true }, 'report:'+id) }
async function cancel(id?:string, source?:'manual'|'schedule'|'error_code'|'passive') { await action(async () => { await api.cancel(id,source); await refreshJobs() }, 'cancel:'+(id ?? source)) }
async function remove(id:string) { await action(async () => { await api.delete(id); historySelected.value=historySelected.value.filter(x=>x!==id); await refreshJobs() }, 'delete:'+id) }
function openDelete(ids:string[]) { deleteIds.value=ids; deleteOpen.value=true }
async function removeSelected() { await action(async () => { const ids=deleteIds.value; const r=await api.deleteMany(ids); deleteOpen.value=false; historySelected.value=historySelected.value.filter(id=>!ids.includes(id)); await refreshJobs(); notice.value=`已删除 ${r.deleted} 条检测记录${r.skipped ? `，${r.skipped} 条正在执行或处理操作已跳过` : ''}。` }, 'delete-selected') }
async function retryDisable(id:string) { await action(async () => { await api.retryDisable(id); await refreshJobs(); await loadAccounts('verify'); if(report.value?.id===id) report.value=await api.report(id) }, 'retry-disable') }
const groupName = (id: string) => allGroups.value.find(g => g.id === id)?.name || id
const groupNames = (ids: string[]) => ids.map(groupName).join('、')
const originalName = (ids: string[]) => ids.length ? groupNames(ids) : '未分组'
const restoreLabel = (c: Config, original?: string[]) => c.restoreOriginal
  ? (original ? `原分组（${originalName(original)}）` : '各账户原分组')
  : groupNames(normalGroups(c))
const inGroups = (a: Account, ids: string[]) => a.groups.length === ids.length && a.groups.every(g => ids.includes(g.id))
const moveHint = (a: Account, ids: string[]) => `${inGroups(a, ids) ? '已在' : '移入'}「${groupNames(ids)}」`
const processingAccounts = computed(() => new Set(jobs.value.filter(j => !historyDeletable(j)).map(j => j.accountId)))
const canMoveGroup = (a: Account, ids?: string[]) => a.supported && !busy.value && !processingAccounts.value.has(a.id) && (!ids || !inGroups(a, ids))
type MoveGroup = 'normal' | 'degraded' | 'original'
const moveOpen = ref(false)
useVisibleArea(computed(() => !!error.value || !!notice.value))
const pendingMove = ref<{ group: MoveGroup; target: string[]; rows: Account[]; skipped: number; missing: number; single: boolean }>()
const moveOptions = computed(() => {
  function fixed(group: 'normal' | 'degraded', label: string, target: string[], setting: string) {
    const rows = target.length ? selectedAccounts.value.filter(a => canMoveGroup(a, target)) : []
    return {
      group, label, target, rows,
      hint: !target.length ? `请先在参数配置中选择${setting}` : rows.length ? `移入「${groupNames(target)}」` : '所选账户已在目标分组或暂不可移组',
    }
  }
  const restore = manualOriginal.value
    ? { group: 'original' as const, label: '全部移回原分组', target: [], hint: '按账户分别恢复原分组',
        rows: selectedAccounts.value.filter(a => canMoveGroup(a, a.originalGroupIds)) }
    : fixed('normal', '全部移回正常', normalTargets.value, '正常分组')
  return [restore, fixed('degraded', '全部移入降智', degradedTargets.value, '降智目标分组')]
})
function openMove(group: MoveGroup, target: string[], candidates: Account[], single = false) {
  const rows = group === 'original' ? candidates.filter(a => a.originalGroupIds !== undefined) : candidates
  if (!rows.length) {
    notice.value = ''
    error.value = `${single ? candidates[0].email || candidates[0].name : '所选账户'} 无历史原分组信息，请核对账户分组。`
    return
  }
  pendingMove.value = { group, target, rows, missing: candidates.length - rows.length, single, skipped: single ? 0 : selectedAccounts.value.length - rows.length }
  moveOpen.value = true
}
async function moveSelected() {
  const move = pendingMove.value
  if (!move) return
  await action(async () => {
    const targets = new Map<string, string[]>()
    const batches = new Map<string, { target: string[]; ids: string[] }>()
    for (const row of move.rows) {
      const target = move.group === 'original' ? row.originalGroupIds! : move.target
      targets.set(row.id, target)
      const key = JSON.stringify([...target].sort())
      if (!batches.has(key)) batches.set(key, { target, ids: [] })
      batches.get(key)!.ids.push(row.id)
    }
    const updated = new Set<string>()
    let submitted = 0
    let failure = ''
    try {
      // CPR accepts at most 1000 distinct accounts in one transaction.
      for (const { target, ids } of batches.values()) {
        for (let start = 0; start < ids.length; start += 1000) {
          const batch = ids.slice(start, start + 1000)
          const result = await api.moveAccounts(batch, move.group, target)
          for (const id of result.movedIds) updated.add(id)
          submitted += batch.length
        }
      }
    } catch (e) {
      failure = (e as Error).message
    }
    moveOpen.value = false
    let rows: Account[]
    try {
      rows = await loadAccounts('verify')
    } catch (e) {
      throw new Error(`${failure} 无法核对移组结果，请刷新账户后确认。${(e as Error).message}`)
    }
    const verified = new Set(rows.filter(a => updated.has(a.id) && inGroups(a, targets.get(a.id)!)).map(a => a.id))
    selected.value = selected.value.filter(id => !verified.has(id))
    const skipped = move.skipped + submitted - updated.size
    const actionText = move.group === 'original'
      ? (move.single ? '移回原分组' : '移回各自的原分组')
      : `移入「${groupNames(move.target)}」`
    const summary = `已将 ${verified.size} 个账户${actionText}${skipped ? `，跳过 ${skipped} 个` : ''}。`
    if (failure || updated.size !== verified.size) {
      error.value = `${summary}${move.rows.length - submitted + updated.size - verified.size} 个账户未确认移组，请核对后重试。${failure}`
    } else if (move.missing) {
      error.value = summary + `${move.missing} 个账户无历史原分组信息。`
    } else {
      notice.value = summary
    }
  }, 'move-selected')
}
async function moveAccountGroup(a: Account, group: 'normal' | 'degraded', ids: string[]) {
  await action(async () => {
    const { moved } = await api.moveAccountGroup(a.id, group)
    await loadAccounts('verify')
    const name = a.email || a.name
    notice.value = moved ? `已将 ${name} 移入「${groupNames(ids)}」。` : `${name} 已在「${groupNames(ids)}」。`
  }, `move:${a.id}:${group}`)
}
async function retryGroup(id:string) { await action(async () => { await api.retryGroup(id); await refreshJobs(); await loadAccounts('verify'); if(report.value?.id===id) report.value=await api.report(id) }, 'retry-group') }
// The toolbar shows its separator only once content scrolls beneath it.
const sentinel = ref<HTMLElement>()
let toolbarObserver: IntersectionObserver | undefined
onMounted(() => {
  if (!sentinel.value || typeof IntersectionObserver === 'undefined') return
  toolbarObserver = new IntersectionObserver(([entry]) => { scrolled.value = !entry?.isIntersecting })
  toolbarObserver.observe(sentinel.value)
})
onMounted(() => {
  document.addEventListener('visibilitychange', visibilityChanged)
  clockTimer = setInterval(() => { clock.value = Date.now() }, 1000)
  void loadConfig()
  void loadAccounts('initial')
})
onUnmounted(() => { disposed=true; toolbarObserver?.disconnect(); if(timer) clearTimeout(timer); if(clockTimer) clearInterval(clockTimer); document.removeEventListener('visibilitychange',visibilityChanged) })
</script>

<template>
  <main class="app">
    <div ref="sentinel" class="toolbar-sentinel" aria-hidden="true" />
    <header class="topbar" :class="{ scrolled }">
      <nav class="nav-tabs" aria-label="检测插件导航" :style="{ '--tab-index': tabIndex, '--tab-count': tabs.length }">
        <span class="nav-thumb" aria-hidden="true" />
        <button v-for="t in tabs" :key="t.key" type="button" class="nav-tab" :class="{ active: tab===t.key }" :aria-current="tab===t.key ? 'page' : undefined" @click="tab=t.key"><component :is="t.icon" :size="16" aria-hidden="true" /><span>{{ t.label }}</span></button>
      </nav>
      <span v-if="banks" class="bank-chip" :title="`指纹库提交 ${banks.active.commit}`">指纹库 <code class="mono">{{ banks.active.commit.slice(0,7) }}</code><span aria-hidden="true">·</span>{{ banks.active.models.length }} 个模型</span>
    </header>

    <ToastRegion :error="error" :notice="notice" @close-error="error=''" @close-notice="notice=''" />
    <p v-if="configLoading" class="loading-line" role="status"><LoaderCircle :size="14" class="spin" aria-hidden="true" />正在读取插件配置…</p>
    <div v-if="configError" class="notice review-actions tone-warning" role="alert">
      <span>读取插件配置失败。{{ configError }}</span>
      <ZButton size="small" @click="loadConfig">重试读取配置</ZButton>
    </div>
    <p v-if="firstLoad" class="loading-line" role="status"><LoaderCircle :size="14" class="spin" aria-hidden="true" />正在读取账户列表…</p>
    <div v-if="accountsError" class="notice review-actions tone-warning" role="alert">
      <span>读取账户列表失败。{{ accountsError }}</span>
      <ZButton v-if="pausedSync" size="small" @click="loadAccounts('resume')">继续加载（已读取 {{ pausedSync.offset }}）</ZButton>
      <ZButton size="small" @click="loadAccounts()">重试读取账户</ZButton>
    </div>
    <p v-if="progressError" class="notice tone-warning" role="status">任务进度刷新失败，将自动重试。{{ progressError }}</p>

    <div v-if="tab==='accounts'" key="accounts" class="view">
      <div v-if="config?.reviewTestGroup" class="notice review-actions tone-warning" role="status">
        <TriangleAlert :size="15" /><span>升级后检测前移组和未降智自动移回已关闭。请核对待测试分组和正常分组。</span>
        <ZButton size="small" @click="settingsSection='actions'; tab='settings'">核对待测试分组</ZButton>
      </div>
      <div v-if="config?.reviewScheduleActions" class="notice review-actions tone-warning" role="status">
        <TriangleAlert :size="15" /><span>定时计划已改用全局检测参数，确认降智后自动移组当前{{ config.autoMoveGroup ? '开启' : '关闭' }}。</span>
        <ZButton size="small" @click="settingsSection='actions'; tab='settings'">核对降智处理</ZButton>
      </div>
      <section class="overview" aria-label="账户概览" :aria-busy="firstLoad || undefined">
        <button type="button" class="ov-tile ov-filter tone-primary" :class="{ active: listMode==='all' }" :aria-pressed="listMode==='all'" :aria-label="`全部账户 ${accounts.length}`" aria-describedby="ov-all-foot" @click="resultFilter='';queueOnly=false">
          <span class="ov-head"><span class="ov-icon"><Users :size="15" /></span><span class="ov-label">全部账户</span></span>
          <span class="ov-value tabular"><span v-if="firstLoad" class="skeleton" aria-hidden="true" /><template v-else>{{ accounts.length }}</template></span>
          <span id="ov-all-foot" class="ov-foot">可检测 {{ detectable }} · 已停用 {{ disabledCount }}</span>
        </button>
        <button type="button" class="ov-tile ov-filter" :class="[{ active: listMode==='queue' }, activeJobs ? 'tone-primary' : '']" :aria-pressed="listMode==='queue'" :aria-label="`检测队列 ${activeJobs}`" aria-describedby="ov-queue-foot" @click="resultFilter='';queueOnly=true">
          <span class="ov-head"><span class="ov-icon"><Activity :size="15" /></span><span class="ov-label">检测队列</span></span>
          <span class="ov-value tabular"><span v-if="firstLoad" class="skeleton" aria-hidden="true" /><template v-else>{{ activeJobs }}</template></span>
          <span id="ov-queue-foot" class="ov-foot">{{ activeJobs ? `进行中 ${runningJobs} · 排队 ${activeJobs - runningJobs}` : '当前空闲' }}</span>
        </button>
        <button type="button" class="ov-tile ov-filter" :class="[{ active: listMode==='degraded' }, degradedCount ? 'tone-danger' : '']" :aria-pressed="listMode==='degraded'" :aria-label="`确认降智 ${degradedCount}`" aria-describedby="ov-degraded-foot" @click="resultFilter='degraded';queueOnly=false">
          <span class="ov-head"><span class="ov-icon"><ShieldAlert :size="15" /></span><span class="ov-label">确认降智</span></span>
          <span class="ov-value tabular"><span v-if="firstLoad" class="skeleton" aria-hidden="true" /><template v-else>{{ degradedCount }}</template></span>
          <span id="ov-degraded-foot" class="ov-foot">未降智 {{ noMatchCount }} · 未检测 {{ untestedCount }}</span>
        </button>
        <div class="ov-tile ov-status schedule-tile" :class="autoEnabled ? 'tone-success' : ''">
          <span class="ov-head"><span class="ov-icon"><CalendarClock :size="15" /></span><span class="ov-label">定时检测</span><span v-if="autoEnabled" class="pill dot tone-success">已开启</span></span>
          <span class="ov-value ov-text" :class="{ off: !autoEnabled }" :title="autoTitle"><span v-if="firstLoad" class="skeleton wide" aria-hidden="true" /><template v-else>{{ autoPeriod }}</template></span>
          <span class="ov-foot next-run" :title="nextRun != null ? `下次自动检测：${date(nextRun)}` : '当前没有待执行的自动检测'"><span>下次检测 <b>{{ runWhen }}</b></span><span v-if="firstPlan" class="plan-next-name" :title="firstPlan.name">{{ firstPlan.name }}</span></span>
          <span v-if="scheduleError" class="ov-foot text-warning" :title="scheduleError">{{ scheduleError }}</span>
        </div>
        <div class="ov-tile ov-status trigger-tile" :class="`tone-${triggerTone}`">
          <span class="ov-head"><span class="ov-icon"><Zap :size="15" /></span><span class="ov-label">{{ errorTrigger?.passive ? '自动触发' : '日志触发' }}</span><span v-if="errorTrigger?.enabled" class="pill dot" :class="`tone-${triggerTone}`">{{ errorTrigger.error ? '异常' : '监听中' }}</span></span>
          <template v-if="errorTrigger?.enabled">
            <span class="ov-value ov-codes" title="命中任一条件时自动检测对应账户"><span v-if="errorTrigger.passive" class="code-chip">被动检测</span><span v-for="c in errorTrigger.codes" :key="c" class="code-chip mono">{{ c }}</span></span>
            <span v-if="errorTrigger.error" class="ov-foot text-warning" :title="errorTrigger.error"><TriangleAlert :size="12" aria-hidden="true" /> {{ errorTrigger.error }}</span>
            <span class="ov-foot trigger-stats tabular">
              <span :title="date(errorTrigger.matchedAt)">最近触发 <b>{{ errorTrigger.matchedAt ? timeOfDay.format(errorTrigger.matchedAt) : '—' }}</b></span>
              <span>累计触发 <b>{{ errorTrigger.matchedTotal }}</b> 次</span>
            </span>
            <button v-if="errorTrigger.matchedAt" type="button" class="ov-foot last-hit"
              aria-haspopup="dialog" :title="`${errorTrigger.matchedAccount || '—'} · ${errorTrigger.matchedCode} · ${date(errorTrigger.matchedAt)}`"
              @click="showLastHit">
              <span class="hit-account">{{ errorTrigger.matchedAccount || '—' }}</span>
              <span class="hit-field">{{ hitField }}</span>
              <ChevronRight :size="13" aria-hidden="true" />
            </button>
            <span v-else class="ov-foot">暂无命中记录</span>
          </template>
          <template v-else>
            <span class="ov-value ov-text off">未开启</span>
            <span class="ov-foot">在参数配置中填写触发错误码后启用</span>
          </template>
        </div>
      </section>

      <section class="panel list-panel">
        <div class="list-toolbar">
          <div class="list-filters">
            <ZInput v-model="search" class="list-search" placeholder="名称、邮箱或 ID" clearable aria-label="搜索账户"><template #prefix><Search :size="15" /></template></ZInput>
            <ZSelect v-model="plan" class="list-filter" :options="plans" aria-label="订阅类型筛选" />
            <ZSelect v-model="state" class="list-filter" :options="statuses" aria-label="账户状态筛选" />
            <ZSelect v-model="group" class="list-filter" :options="groups" aria-label="账户分组筛选" />
            <ZSelect v-if="dutyFilter || accounts.some(a=>a.scheduleDuty)" v-model="dutyFilter" class="list-filter" :options="dutyOptions" aria-label="排班筛选" />
            <ZSelect v-model="resultFilter" class="list-filter" :options="resultOptions" aria-label="检测结果筛选" @change="queueOnly=false" />
          </div>
          <Transition name="ui-reveal"><div v-if="activeJobs" class="queue-bar" role="region" aria-label="检测队列">
            <span class="queue-text"><Activity :size="15" aria-hidden="true" /><span>队列中 <b class="tabular">{{ activeJobs }}</b> 个检测任务</span><span class="queue-parts">{{ queueBreakdown }}</span></span>
            <span class="queue-actions">
              <ZButton v-if="manualJobs" size="small" :disabled="busy" :loading="pending==='cancel:manual'" @click="cancel(undefined,'manual')"><template #icon><Square :size="12" /></template>停止手动队列</ZButton>
              <ZButton v-if="scheduledJobs" size="small" :disabled="busy" :loading="pending==='cancel:schedule'" @click="cancel(undefined,'schedule')"><template #icon><Square :size="12" /></template>停止自动队列</ZButton>
              <ZButton v-if="passiveJobs" size="small" :disabled="busy" :loading="pending==='cancel:passive'" @click="cancel(undefined,'passive')"><template #icon><Square :size="12" /></template>停止被动触发队列</ZButton>
              <ZButton v-if="triggeredJobs" size="small" :disabled="busy" :loading="pending==='cancel:error_code'" @click="cancel(undefined,'error_code')"><template #icon><Square :size="12" /></template>停止日志触发队列</ZButton>
            </span>
          </div></Transition>
          <div class="list-actions">
            <Transition name="ui-reveal"><div v-if="selectedAccounts.length > 1" class="move-actions" role="group" aria-label="批量移组">
              <ZButton v-for="option in moveOptions" :key="option.group" size="small" :class="option.group"
                :title="option.hint" :disabled="busy || !option.rows.length"
                @click="openMove(option.group, option.target, option.rows)">{{ option.label }}</ZButton>
            </div></Transition>
            <ZButton :disabled="busy || accountsLoading" :loading="accountsLoading" @click="loadAccounts()"><template #icon><RefreshCw :size="15" /></template>刷新账户</ZButton>
            <ZButton type="primary" :disabled="busy || !chosen.length" @click="openSubmit(chosen.map(a=>a.id))"><template #icon><Play :size="15" /></template>检测所选（{{ chosen.length }}）</ZButton>
          </div>
        </div>
        <div class="selection-bar" :class="{ 'has-selection': selectedAccounts.length }">
          <ZCheckbox :model-value="allPage" :disabled="!pageCandidates.length || busy" label="选择当前页" @change="selectPage" />
          <small v-if="accountsLoading && !firstLoad" class="cell-sub">同步中…</small>
          <small v-else-if="syncedAt" class="cell-sub" :title="date(syncedAt)">上次同步 {{ new Date(syncedAt).toLocaleTimeString() }}</small>
          <span class="selection-count">已选 <b>{{ selectedAccounts.length }}</b> 个 · 匹配 <b>{{ filtered.length }}</b> 个</span>
          <ZButton v-if="selected.length" size="small" variant="text" :disabled="busy" @click="selected=[]">清空选择</ZButton>
          <ZButton v-if="resultFilter || queueOnly" size="small" variant="text" @click="resultFilter='';queueOnly=false">清除结果筛选</ZButton>
        </div>
        <ZSelect v-model="mobileSort" class="mobile-sort" :options="mobileSortOptions" aria-label="账户排序" />
        <ZTable class="account-table" :sort="accountSort" @sort-change="accountSort=$event" :columns="columns" :data="visible" :row-key="a=>a.id" :loading="firstLoad" empty-text="没有匹配的账户">
          <template #empty>
            <ZEmpty v-if="accountsError" :icon="CircleAlert" title="无法读取账户" description="请重试读取账户列表。" surface="none" class="table-empty" />
            <ZEmpty v-else-if="accounts.length" :icon="SearchX" title="没有匹配的账户" description="调整搜索词或筛选条件后再试。" surface="none" class="table-empty"><template v-if="filtersActive" #action><ZButton size="small" @click="clearFilters">清除全部筛选</ZButton></template></ZEmpty>
            <ZEmpty v-else :icon="Users" title="暂无账户" description="在 CPR 中添加账户后，会在这里列出可检测的账户。" surface="none" class="table-empty" />
          </template>
          <template #select="{row}"><ZCheckbox :model-value="selected.includes(row.id)" :disabled="busy || (!selected.includes(row.id) && !canSelect(row))" :aria-label="`选择 ${row.email || row.name}`" @change="checked=>selectOne(row.id,checked)" /></template>
          <template #identity="{row}"><div class="identity"><span class="avatar" aria-hidden="true">{{ (row.email || row.name || '?').slice(0,1).toUpperCase() }}</span><div><b :title="row.email || row.name">{{ row.email || row.name }}</b><small :title="row.id">{{ row.email && row.name && row.name !== row.email ? `${row.name} · ${row.provider}` : row.provider }}</small></div></div></template>
          <template #plan="{row}"><span class="pill plan-pill" :style="planStyle(row.planType)" :title="row.planType || undefined">{{ row.planType || '未知' }}</span></template>
          <template #groups="{row}">
            <div class="tag-list">
              <span v-for="g in row.groups" :key="g.id" class="pill group-pill" :title="g.name"
                :class="g.id === config?.targetGroupId ? 'tone-danger' : g.id === config?.pendingGroupId ? 'test-group' : ''">{{ g.name }}</span>
              <span v-if="!row.groups.length" class="cell-empty">未分组</span>
            </div>
          </template>
          <template #status="{row}"><span class="pill dot account-status" :class="`tone-${accountTone(row)}`">{{ status(row) }}</span>
            <div v-if="row.scheduleDuty" class="cell-sub">{{ duties[row.scheduleDuty] || '排班未知' }}</div>
          </template>
          <template #result="{row}">
            <span v-if="!row.supported" class="cell-empty">暂不支持此提供方</span>
            <div v-else-if="jobOf(row)" class="cell-stack">
              <div class="cell-line">
                <span class="pill dot" :class="[`tone-${verdictTone(shownVerdict(jobOf(row)!))}`, { pulse: active(jobOf(row)) }]">{{ verdict(shownVerdict(jobOf(row)!)) }}</span>
                <span v-if="(jobOf(row)!.detectionMethod ?? 'fingerprint') !== 'fingerprint' || (jobOf(row)!.detectionMethods?.length ?? 0) > 1" class="cell-method">{{ (jobOf(row)!.detectionMethods ?? [jobOf(row)!.detectionMethod ?? 'fingerprint']).map(m => detectionMethodLabels[m]).join(' → ') }}</span>
                <span v-if="jobOf(row)!.prediction" class="cand-inline" :class="{ 'is-degraded': degradedModels.has(jobOf(row)!.prediction!) }" :title="`最高候选 ${jobOf(row)!.prediction} · ${jobOf(row)!.probability == null ? '仅排名' : percent(jobOf(row)!.probability)}`"><span class="mono">{{ jobOf(row)!.prediction }}</span><b class="tabular">{{ jobOf(row)!.probability == null ? '仅排名' : percent(jobOf(row)!.probability) }}</b></span>
              </div>
              <span v-if="active(jobOf(row)!) && conclusion(row)" class="cell-sub">上次结论 · {{ verdict(conclusion(row)!.verdict) }}</span>
              <span v-if="detailText(jobOf(row)!)" class="cell-sub live-progress" :class="detailClass(jobOf(row)!)" role="status" :title="detailText(jobOf(row)!)">{{ detailText(jobOf(row)!) }}</span>
            </div>
            <span v-else class="cell-empty">尚未检测</span>
          </template>
          <template #time="{row}">
            <div v-if="jobOf(row)" class="cell-stack">
              <time class="cell-time tabular" :title="date(jobOf(row)!.finishedAt || jobOf(row)!.createdAt)">{{ when(jobOf(row)!.finishedAt || jobOf(row)!.createdAt) }}</time>
              <div v-if="trend(row).length > 1" class="account-trend" role="group" aria-label="最近检测记录，右侧最新">
                <button v-for="item in trend(row)" :key="item.id" type="button" :class="resultCategory(item)" :disabled="busy" :title="trendTitle(item)" :aria-label="trendTitle(item)" @click.stop="openReport(item.id)" />
              </div>
              <span class="detection-source" :class="`src-${jobOf(row)!.source}`" :title="sourceLabel(jobOf(row)!.source, jobOf(row)!.triggerCode, jobOf(row)!.plan?.name)">{{ sourceLabel(jobOf(row)!.source, jobOf(row)!.triggerCode, jobOf(row)!.plan?.name) }}</span>
            </div>
            <span v-else class="cell-empty">—</span>
          </template>
          <template #actions="{row}">
            <div class="row-actions">
              <ZButton size="small" :disabled="!canDetect(row) || busy" @click="openSubmit([row.id])">检测</ZButton>
              <ZButton v-if="manualOriginal" size="small" :disabled="!canMoveGroup(row, row.originalGroupIds)" :title="row.originalGroupIds ? '移回「' + originalName(row.originalGroupIds) + '」' : '无历史原分组信息'" @click="openMove('original', [], [row], true)">移回原分组</ZButton>
              <ZButton v-else-if="normalTargets.length" size="small" :disabled="!canMoveGroup(row, normalTargets)" :loading="pending===`move:${row.id}:normal`" :title="moveHint(row, normalTargets)" @click="moveAccountGroup(row, 'normal', normalTargets)">移回正常</ZButton>
              <ZButton v-if="degradedTargets.length" size="small" :disabled="!canMoveGroup(row, degradedTargets)" :loading="pending===`move:${row.id}:degraded`" :title="moveHint(row, degradedTargets)" @click="moveAccountGroup(row, 'degraded', degradedTargets)">移入降智</ZButton>
              <ZButton v-if="jobOf(row)" size="small" variant="text" :disabled="busy" :loading="pending===`report:${jobOf(row)!.id}`" @click="openReport(jobOf(row)!.id)">报告</ZButton>
            </div>
          </template>
        </ZTable>
        <div class="list-footer"><ZPagination v-model:current-page="page" v-model:page-size="pageSize" :total="filtered.length" :page-sizes="[10,20,50,100]" /></div>
      </section>
    </div>

    <div v-else-if="tab==='settings' && config && banks" key="settings" class="view">
    <Settings :key="settingsKey" :pending="pending" v-model:section="settingsSection"
      v-model:fingerprint-open="fingerprintOpen" v-model:general-open="generalOpen" :config="config" :revision="revision" :banks="banks" :keys="keys" :accounts="accounts" :accounts-ready="accountsReady" :groups="allGroups" :selected="selected" :schedule-states="scheduleStates" @run="runPlan" @downgrade="downgrade" :next-due="nextDue" :schedule-error="scheduleError" :error-trigger="errorTrigger" :busy="busy" @save="save" @bank="bank" @error="error=$event" />
    </div>

    <div v-else-if="tab==='history'" key="history" class="view">
      <section class="overview overview-history" aria-label="检测记录概览">
        <button type="button" class="ov-tile ov-filter tone-primary" :class="{ active: !historyVerdict }" :aria-pressed="!historyVerdict" :aria-label="`全部记录 ${jobs.length}`" @click="historyVerdict=''">
          <span class="ov-head"><span class="ov-icon"><ListChecks :size="15" /></span><span class="ov-label">全部记录</span></span>
          <span class="ov-value tabular">{{ jobs.length }}</span>
        </button>
        <button type="button" class="ov-tile ov-filter" :class="[{ active: historyVerdict==='degraded' }, historyCounts.degraded ? 'tone-danger' : '']" :aria-pressed="historyVerdict==='degraded'" :aria-label="`降智记录 ${historyCounts.degraded}`" @click="historyVerdict='degraded'">
          <span class="ov-head"><span class="ov-icon"><ShieldAlert :size="15" /></span><span class="ov-label">降智</span></span>
          <span class="ov-value tabular">{{ historyCounts.degraded }}</span>
        </button>
        <button type="button" class="ov-tile ov-filter tone-success" :class="{ active: historyVerdict==='no_match' }" :aria-pressed="historyVerdict==='no_match'" :aria-label="`未降智记录 ${historyCounts.no_match}`" @click="historyVerdict='no_match'">
          <span class="ov-head"><span class="ov-icon"><CircleCheck :size="15" /></span><span class="ov-label">未降智</span></span>
          <span class="ov-value tabular">{{ historyCounts.no_match }}</span>
        </button>
        <button type="button" class="ov-tile ov-filter" :class="{ active: historyVerdict==='other' }" :aria-pressed="historyVerdict==='other'" :aria-label="`其他记录 ${historyCounts.other}`" @click="historyVerdict='other'">
          <span class="ov-head"><span class="ov-icon"><CircleAlert :size="15" /></span><span class="ov-label" title="进行中、疑似、证据不足、失败或已取消">其他</span></span>
          <span class="ov-value tabular">{{ historyCounts.other }}</span>
        </button>
      </section>
      <section class="panel list-panel">
        <div class="list-toolbar">
          <div class="list-filters">
            <ZInput v-model="historySearch" class="list-search" placeholder="搜索账户名称或ID" clearable aria-label="搜索历史账户"><template #prefix><Search :size="15" /></template></ZInput>
            <ZSelect v-if="historyPlans.length>1 || historyPlan" v-model="historyPlan" class="list-filter" :options="historyPlans" aria-label="历史定时计划筛选" />
            <ZSelect v-model="historyVerdict" class="list-filter" :options="resultOptions" aria-label="历史结论筛选" />
          </div>
          <div class="list-actions">
            <span class="list-hint">保留各轮概率、参数及指纹库版本</span>
            <ZButton :disabled="busy" :loading="pending==='refresh-history'" @click="action(refreshJobs,'refresh-history')"><template #icon><RefreshCw :size="15" /></template>刷新</ZButton>
          </div>
        </div>
        <div class="selection-bar" :class="{ 'has-selection': selectedHistory.length }">
          <ZCheckbox :model-value="allHistory" :disabled="!historyCandidates.length || busy" :label="allHistory ? '取消全选' : `全选筛选结果（${historyCandidates.length}）`" @change="selectHistoryAll" />
          <span class="selection-count">已选 <b>{{ selectedHistory.length }}</b> 条 · 匹配 <b>{{ history.length }}</b> 条</span>
          <ZButton v-if="historySelected.length" size="small" variant="text" @click="historySelected=[]">清空选择</ZButton>
          <ZButton v-if="historyVerdict" size="small" variant="text" @click="historyVerdict=''">清除结论筛选</ZButton>
          <span class="selection-tail"><ZButton type="danger" variant="plain" size="small" :disabled="busy || !selectedHistory.length" @click="openDelete(selectedHistory.map(j=>j.id))">删除所选（{{ selectedHistory.length }}）</ZButton></span>
        </div>
        <ZTable class="history-table" :columns="historyColumns" :data="visibleHistory" :row-key="j=>j.id" empty-text="还没有检测记录">
          <template #empty>
            <ZEmpty v-if="jobs.length && historyFiltersActive" :icon="SearchX" title="没有匹配的检测记录" description="调整搜索词或筛选条件后再试。" surface="none" class="table-empty"><template #action><ZButton size="small" @click="clearHistoryFilters">清除全部筛选</ZButton></template></ZEmpty>
            <ZEmpty v-else :icon="History" title="还没有检测记录" description="在账户检测中选择账户并开始检测后，结果会保存在这里。" surface="none" class="table-empty" />
          </template>
          <template #select="{row}"><ZCheckbox :model-value="historySelected.includes(row.id)" :disabled="!historyDeletable(row) || busy" :aria-label="`选择 ${row.accountName} 的检测记录 ${date(row.createdAt)}`" @change="checked=>selectHistoryOne(row.id,checked)" /></template>
          <template #account="{row}"><div class="identity"><span class="avatar" aria-hidden="true">{{ (row.accountName || '?').slice(0,1).toUpperCase() }}</span><div><b :title="row.accountName">{{ row.accountName }}</b><small class="mono" :title="row.id">{{ row.accountId }}</small></div></div></template>
          <template #result="{row}">
            <div class="cell-stack">
              <span class="pill dot" :class="[`tone-${verdictTone(shownVerdict(row))}`, { pulse: active(row) }]">{{ verdict(shownVerdict(row)) }}</span>
              <span v-if="detailText(row)" class="cell-sub" :class="detailClass(row)" :title="detailText(row)">{{ detailText(row) }}</span>
            </div>
          </template>
          <template #model="{row}">
            <span v-if="(row.detectionMethod ?? 'fingerprint') !== 'fingerprint' || (row.detectionMethods?.length ?? 0) > 1" class="src-pill">{{ (row.detectionMethods ?? [row.detectionMethod ?? 'fingerprint']).map(m => detectionMethodLabels[m]).join(' → ') }}</span>
            <div v-else-if="row.prediction" class="cand" :class="{ 'is-degraded': degradedModels.has(row.prediction) }">
              <span class="cand-name mono" :title="row.prediction">{{ row.prediction }}</span>
              <span class="cand-meter"><span class="meter" aria-hidden="true"><i :style="{ width: `${(row.probability ?? 0) * 100}%` }" /></span><b class="tabular">{{ row.probability == null ? '仅排名' : percent(row.probability) }}</b></span>
            </div>
            <span v-else class="cell-empty">—</span>
          </template>
          <template #createdAt="{row}">
            <div class="cell-stack">
              <time class="cell-time tabular" :title="date(row.createdAt)">{{ when(row.createdAt) }}</time>
              <span class="detection-source" :class="`src-${row.source}`" :title="sourceLabel(row.source, row.triggerCode, row.plan?.name)">{{ sourceLabel(row.source, row.triggerCode, row.plan?.name) }}</span>
            </div>
          </template>
          <template #actions="{row}"><div class="row-actions"><ZButton size="small" variant="text" :disabled="busy" :loading="pending===`report:${row.id}`" @click="openReport(row.id)">报告</ZButton><ZButton v-if="active(row)" size="small" variant="text" :disabled="busy" :loading="pending===`cancel:${row.id}`" @click="cancel(row.id)">取消</ZButton><ZButton v-else size="small" variant="text" class="row-delete" :disabled="busy || !historyDeletable(row)" :loading="pending===`delete:${row.id}`" @click="remove(row.id)">删除</ZButton></div></template>
        </ZTable>
        <div class="list-footer"><ZPagination v-model:current-page="historyPage" v-model:page-size="historySize" :total="history.length" :page-sizes="[10,20,50,100]" /></div>
      </section>
    </div>

    <Observations v-else-if="tab==='observations'" :accounts="accounts" :error-trigger="errorTrigger" @error="error=$event" />

    <ViewportDialog v-model="hitOpen" title="最近命中" width="25rem">
      <dl v-if="lastHit" class="rpt-kv">
        <div><dt>账户</dt><dd class="selectable">{{ lastHit.matchedAccount || '—' }}</dd></div>
        <div><dt>命中条件</dt><dd class="selectable">{{ lastHit.matchedCode ?? '—' }}</dd></div>
        <div><dt>命中时间</dt><dd>{{ date(lastHit.matchedAt) }}</dd></div>
      </dl>
      <template #footer><ZButton @click="hitOpen=false">关闭</ZButton></template>
    </ViewportDialog>

    <ViewportDialog v-model="moveOpen" :title="pendingMove?.single ? '确认移回原分组' : '确认批量移组'" width="32rem" :close-on-click-modal="!busy">
      <div v-if="pendingMove" class="dlg">
        <template v-if="pendingMove.group === 'original'">
          <p class="dlg-lead">将 <b>{{ pendingMove.rows.length }}</b> 个账户移回以下原分组。</p>
          <dl class="original-targets">
            <div v-for="a in pendingMove.rows" :key="a.id">
              <dt>{{ a.email || a.name }}</dt><dd>{{ originalName(a.originalGroupIds!) }}</dd>
            </div>
          </dl>
        </template>
        <template v-else>
          <p class="dlg-lead">将已选的 <b>{{ pendingMove.rows.length }}</b> 个账户移入「<b>{{ groupNames(pendingMove.target) }}</b>」。</p>
          <div class="dlg-accounts">
            <span v-for="a in pendingMove.rows.slice(0, 6)" :key="a.id" class="pill group-pill">{{ a.email || a.name }}</span>
            <span v-if="pendingMove.rows.length > 6" class="pill tone-neutral">另 {{ pendingMove.rows.length - 6 }} 个</span>
          </div>
        </template>
        <p v-if="pendingMove.missing" class="help text-danger">另有 {{ pendingMove.missing }} 个账户无历史原分组信息，将跳过。</p>
        <p v-if="pendingMove.skipped > pendingMove.missing" class="help">另有 {{ pendingMove.skipped - pendingMove.missing }} 个账户已在目标分组或暂不可移组，将跳过。</p>
        <div class="notice tone-warning"><TriangleAlert :size="15" /><span>目标分组将替换账户的全部当前分组，调度状态保持不变。</span></div>
      </div>
      <template #footer><ZButton :disabled="busy" @click="moveOpen=false">取消</ZButton><ZButton type="primary" :loading="pending==='move-selected'" :disabled="busy" @click="moveSelected">确认移组</ZButton></template>
    </ViewportDialog>

    <ViewportDialog v-model="confirmOpen" title="开始账户检测" width="34rem" :close-on-click-modal="!busy">
      <div class="dlg">
        <div class="dlg-summary">
          <div class="dlg-count"><b class="tabular">{{ confirmIds.length }}</b><span>个账户</span></div>
          <dl class="dlg-facts">
            <div><dt>请求模型</dt><dd class="mono">{{ config ? checkModels(config) : '—' }}</dd></div>
            <div><dt>计量 Key</dt><dd>{{ keyName }}</dd></div>
          </dl>
        </div>
        <div v-if="confirmAccounts.length" class="dlg-accounts"><span v-for="(name,i) in confirmAccounts.slice(0,6)" :key="i" class="pill group-pill">{{ name }}</span><span v-if="confirmAccounts.length > 6" class="pill tone-neutral">另 {{ confirmAccounts.length - 6 }} 个</span></div>
        <ul class="dlg-notes"><li>检测顺序 · {{ methodNames(config) }}</li><li v-if="config?.confirmationMethod">疑似降智时追加复检 · {{ detectionMethodLabels[config.confirmationMethod] }}</li><li>提交后立即请求执行，离开页面后后台会继续处理排队任务。</li></ul>
        <div v-if="config?.moveBeforeDetection" class="notice tone-warning"><TriangleAlert :size="15" /><span>检测前将移入 {{ groupName(config.pendingGroupId) }}，替换原有分组。{{ config.autoRestore ? '明确未降智后移回 ' + restoreLabel(config) + '。' : '未启用自动移回。' }}</span></div>
        <div v-if="config?.autoDisable" class="notice tone-warning"><TriangleAlert :size="15" aria-hidden="true" /><span>已开启：确认降智后自动关闭该账户调度。</span></div>
        <div v-if="config?.autoMoveGroup" class="notice tone-warning"><TriangleAlert :size="15" aria-hidden="true" /><span>已开启：确认降智后移入 {{ allGroups.find(g=>g.id===config?.targetGroupId)?.name || config?.targetGroupId }}，替换原有分组。</span></div>
        <div v-if="muteTouched" class="notice tone-info" role="status"><CircleCheck :size="15" aria-hidden="true" /><span v-if="config?.skipDetectConfirm">已设为不再弹出，以后点击检测会直接加入队列。如需再次开启，请前往「参数配置 → 触发方式 → 手动触发」，打开「手动检测前弹出确认窗口」并保存。</span><span v-else>已恢复，检测前会继续弹出此窗口。</span></div>
        <div v-if="error" class="notice tone-danger"><CircleAlert :size="15" aria-hidden="true" /><span>{{ error }}</span></div>
      </div>
      <template #footer><ZButton class="dlg-mute" :loading="pending==='mute-confirm'" :disabled="busy" @click="toggleConfirm">{{ config?.skipDetectConfirm ? '恢复弹出' : '不再弹出' }}</ZButton><ZButton :disabled="busy" @click="confirmOpen=false">取消</ZButton><ZButton type="primary" :loading="pending==='submit'" :disabled="busy" @click="submit">加入检测队列</ZButton></template>
    </ViewportDialog>

    <ViewportDialog v-model="deleteOpen" title="删除检测历史" width="32rem" :close-on-click-modal="!busy">
      <div class="dlg">
        <div class="dlg-lead">确定删除已选的 <b class="tabular">{{ deleteIds.length }}</b> 条检测记录？</div>
        <ul class="dlg-notes"><li>只删除历史与报告，不会恢复已停用账户，也不会改变账户分组或调度状态。</li><li>正在执行或等待关闭调度、移组的记录不会被删除。</li></ul>
      </div>
      <template #footer><ZButton :disabled="busy" @click="deleteOpen=false">取消</ZButton><ZButton type="danger" :loading="pending==='delete-selected'" :disabled="busy" @click="removeSelected">删除 {{ deleteIds.length }} 条</ZButton></template>
    </ViewportDialog>

    <ViewportDialog v-model="reportOpen" title="检测报告" width="60rem">
      <div v-if="report" class="rpt">
        <section class="rpt-summary">
          <div class="rpt-who">
            <span class="avatar" aria-hidden="true">{{ (report.accountName || '?').slice(0,1).toUpperCase() }}</span>
            <div class="rpt-who-text">
              <b>{{ report.accountName }}</b>
              <span class="rpt-who-meta"><span class="src-pill" :class="`src-${report.source || 'manual'}`">{{ sourceLabel(report.source, report.trigger?.code, report.plan?.name) }}</span><span class="mono" :title="report.id">{{ report.accountId }}</span></span>
            </div>
            <ZButton size="small" :disabled="busy" :loading="pending===`report:${report.id}`" @click="openReport(report.id)"><template #icon><RefreshCw :size="14" /></template>刷新报告</ZButton>
          </div>
          <div class="rpt-verdict" :class="`tone-${verdictTone(shownVerdict(report))}`">
            <div class="rpt-verdict-main">
              <span class="rpt-caption">检测结论</span>
              <span class="pill dot lg" :class="[`tone-${verdictTone(shownVerdict(report))}`, { pulse: isActive(report.status) }]">{{ verdict(shownVerdict(report)) }}</span>
            </div>
            <div v-if="reportTop" class="rpt-metric">
              <span class="rpt-caption">最高候选</span>
              <strong class="mono" :class="{ 'text-danger': reportDegraded.has(reportTop.model) }">{{ reportTop.label }}</strong>
            </div>
            <div v-if="reportTop" class="rpt-metric">
              <span class="rpt-caption">置信度</span>
              <strong class="tabular" :title="reportTop.probability == null ? '每轮少于 3 个有效回答，lm-detector 只给排名' : '参考库内封闭集合校准概率'">{{ reportTop.probability == null ? '仅排名' : percent(reportTop.probability) }}</strong>
            </div>
            <div v-if="detailText(report)" class="rpt-status" :class="detailClass(report)" role="status" aria-live="polite">{{ detailText(report) }}</div>
          </div>
          <dl class="rpt-facts">
            <div><dt>请求模型</dt><dd class="mono request-models">{{ checkModels(report.config) }}</dd></div>
            <div><dt>检测顺序</dt><dd>{{ methodNames(report.config) }}</dd></div>
            <div v-if="report.config.confirmationMethod"><dt>确认复检</dt><dd>{{ detectionMethodLabels[report.config.confirmationMethod] }}</dd></div>
            <div v-if="report.triggerGroupVerified"><dt>检测前已移入</dt><dd>{{ groupName(report.config.pendingGroupId) }}</dd></div>
            <div v-if="report.verdict==='no_match' && report.groupState==='moved'"><dt>已移回</dt><dd>{{ restoreLabel(report.config, report.originalGroupIds) }}</dd></div>
            <div><dt>检测轮次</dt><dd class="tabular">{{ report.rounds.length }} 轮</dd></div>
            <div><dt>采样尝试</dt><dd class="tabular">{{ report.attempts.length }} 次</dd></div>
            <div v-if="usesDetectionMethod(report.config, 'fingerprint')"><dt>指纹库</dt><dd class="mono" :title="report.bankHash ?? undefined">{{ report.bankCommit?.slice(0,12) || '—' }}</dd></div>
            <div><dt>{{ report.finishedAt ? '完成时间' : '创建时间' }}</dt><dd class="tabular" :title="date(report.finishedAt || report.createdAt)">{{ when(report.finishedAt || report.createdAt) }}</dd></div>
          </dl>
        </section>

        <TriggerDetails v-if="report.trigger" :trigger="report.trigger" :source="report.source" :when="when(report.trigger.observedAt)" />

        <div v-if="report.disableState==='failed'" class="notice tone-danger rpt-action"><CircleAlert :size="16" aria-hidden="true" /><span>关闭调度操作失败：{{ report.disableError || '请检查宿主状态' }}</span><ZButton size="small" :disabled="busy" :loading="pending==='retry-disable'" @click="retryDisable(report.id)"><template #icon><RotateCcw :size="13" /></template>重试关闭调度</ZButton></div>
        <div v-if="report.groupState==='failed'" class="notice tone-danger rpt-action"><CircleAlert :size="16" aria-hidden="true" /><span>移组操作失败：{{ report.groupError || '请检查宿主状态' }}</span><ZButton size="small" :disabled="busy" :loading="pending==='retry-group'" @click="retryGroup(report.id)"><template #icon><RotateCcw :size="13" /></template>重试移入分组</ZButton></div>

        <section class="rpt-section">
          <dl v-if="report.methodResults?.length" class="rpt-kv">
            <div v-for="(result, i) in report.methodResults" :key="i">
              <dt>{{ result.confirmation ? '复检 · ' : '' }}{{ detectionMethodLabels[result.method] }}</dt>
              <dd>{{ result.message }}</dd>
            </div>
          </dl>
          <div class="rpt-section-head">
            <h3>{{ roundMethod === 'audio' ? '音频检测依据' : roundMethod === 'top_p' ? '上游 top_p' : currentRound && !currentRound.score ? '旧版检测记录' : rankingOnly ? '模型排名' : '模型概率' }}</h3>
            <span v-if="currentRound?.score" class="rpt-families"><span v-for="f in currentRound.score.families" :key="f.family" class="pill tone-neutral">{{ f.display_name }} <b class="tabular">{{ percent(f.probability) }}</b></span></span>
            <ZSelect v-if="report.rounds.length" v-model="roundIndex" class="rpt-round" :options="report.rounds.map((r,i)=>({value:i,label:`第${r.number}轮 · ${r.confirmation ? '复检 ' : ''}${r.method ? detectionMethodLabels[r.method] + ' · ' : ''}${r.verdict === 'degraded' ? '命中降智信号' : verdict(r.verdict)} · ${date(r.finishedAt)}`}))" aria-label="报告轮次" />
          </div>
          <template v-if="currentRound?.score">
            <div class="prob-list">
              <div v-for="(r,i) in shownResults" :key="r.model" class="prob-row" :class="{ top: i===0, degraded: reportDegraded.has(r.model) }">
                <span class="prob-name"><span class="mono" :title="r.model">{{ r.label }}</span><span v-if="reportDegraded.has(r.model)" class="pill sm tone-danger">降智模型</span></span>
                <span class="prob-bar" aria-hidden="true"><i :style="{ width: `${barWidth(r)}%` }" /><s v-if="reportDegraded.has(r.model) && thresholdShown && !rankingOnly" :style="{ left: `${report.config.degradedPercent}%` }" /></span>
                <b class="prob-value tabular">{{ r.probability != null ? percent(r.probability) : (r.score ?? 0).toFixed(2) }}</b>
              </div>
            </div>
            <div class="prob-foot">
              <span class="help">标红为配置的降智模型<template v-if="rankingOnly">；本轮少于 3 个有效回答，显示 lm-detector 排名分（{{ currentRound.score.reason || '无校准置信度' }}）</template><template v-else-if="thresholdShown">，竖线为降智判定阈值 {{ report.config.degradedPercent }}%</template>。</span>
              <button v-if="hiddenModels > 0" type="button" class="link-button" :aria-expanded="showAllModels" @click="showAllModels=!showAllModels">{{ showAllModels ? '收起' : `显示全部 ${sortedResults.length} 个模型` }}</button>
            </div>
          </template>
          <div v-else-if="currentRound?.audio" class="rpt-empty">{{ audioLabels[currentRound.audio] }}</div>
          <div v-else-if="roundMethod === 'top_p' && currentRound" class="rpt-empty">{{ currentRound.topP == null ? '上游未返回有效的 top_p 数值' : `top_p = ${currentRound.topP === 1 ? '1.0' : currentRound.topP}` }}</div>
          <div v-else-if="currentRound" class="rpt-empty">此轮没有模型指纹评分，请重新检测以获取当前结果。</div>
          <div v-else class="rpt-empty">尚无完整轮次结果。</div>
        </section>

        <div class="rpt-folds">
          <details class="rpt-fold">
            <summary><ChevronRight :size="15" class="fold-caret" aria-hidden="true" /><ScrollText :size="15" aria-hidden="true" /><span>配置快照与版本</span><span class="fold-meta mono">{{ report.bankCommit?.slice(0,7) }}</span></summary>
            <div class="fold-body">
              <dl class="rpt-kv grid">
                <div v-for="[k,v] in snapshot" :key="k"><dt>{{ k }}</dt><dd :class="{ mono: /模型|提交/.test(k) }">{{ v }}</dd></div>
              </dl>
              <details class="rpt-json disclosure"><summary>原始 JSON</summary><pre>{{ JSON.stringify({plan:report.plan,config:report.config,bankHash:report.bankHash,bankCommit:report.bankCommit,engineCommit:report.engineCommit},null,2) }}</pre></details>
            </div>
          </details>
          <details class="rpt-fold" :open="report.status === 'failed'">
            <summary><ChevronRight :size="15" class="fold-caret" aria-hidden="true" /><ListChecks :size="15" aria-hidden="true" /><span>请求记录（{{ report.attempts.length }}）</span><span v-if="report.attempts.some(a=>a.error)" class="fold-meta text-danger">失败 {{ report.attempts.filter(a=>a.error).length }} 次</span></summary>
            <ol class="attempt-list fold-body">
              <li v-for="(a,i) in report.attempts" :key="i" class="attempt" :class="{ failed: !!a.error }">
                <span class="attempt-icon"><CircleAlert v-if="a.error" :size="15" /><CircleCheck v-else :size="15" /></span>
                <div class="attempt-main">
                  <div class="attempt-line"><span class="attempt-result">{{ a.error || (a.diagnostics?.method === 'top_p' ? '已读取上游响应' : a.diagnostics?.audio ? audioLabels[a.diagnostics.audio] : report.config.reasoningEffort === 'disabled' ? '旧版请求记录' : a.diagnostics?.partial ? '已接纳部分结果（样本校验通过）' : '有效样本') }}</span><time class="tabular">{{ date(a.at) }}</time></div>
                  <div v-if="a.diagnostics?.method" class="attempt-meta"><span>{{ detectionMethodLabels[a.diagnostics.method] }}</span><span v-if="a.diagnostics.topP != null">top_p = {{ a.diagnostics.topP === 1 ? '1.0' : a.diagnostics.topP }}</span></div>
                  <div v-if="a.diagnostics?.failure" class="attempt-meta">
                    <span v-if="a.diagnostics.failure.classification">失败分类 · <code>{{ a.diagnostics.failure.classification }}</code></span>
                    <span v-if="a.diagnostics.failure.code">错误码 · <code>{{ a.diagnostics.failure.code }}</code></span>
                    <span v-if="a.diagnostics.failure.httpStatus != null">HTTP · {{ a.diagnostics.failure.httpStatus }}</span>
                    <span v-if="a.diagnostics.failure.retryAfterMs != null">上游重试等待 · {{ retryWait(a.diagnostics.failure.retryAfterMs) }}</span>
                  </div>
                  <div class="attempt-meta"><code class="mono selectable">{{ a.requestId || '未取得请求ID' }}</code><span v-if="a.diagnostics">{{ diagText(a.diagnostics) }}</span></div>
                </div>
              </li>
            </ol>
          </details>
        </div>
      </div>
    </ViewportDialog>
  </main>
</template>
