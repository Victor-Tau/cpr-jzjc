<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZInput } from '@codex-proxy/ui/input'
import { ZSelect } from '@codex-proxy/ui/select'
import { ZSegmented } from '@codex-proxy/ui/segmented'
import { ZSwitch } from '@codex-proxy/ui/switch'
import {
  Activity, ArchiveRestore, ArrowDown, ArrowUp, BellRing, CalendarClock, Check, ChevronDown, ChevronLeft, CircleAlert, Clock, Copy, DatabaseBackup, Download, Fingerprint,
  Info, RefreshCw, RotateCcw, Save, ShieldAlert, SlidersHorizontal, TriangleAlert, Undo2, Upload, UserX,
} from '@lucide/vue'
import { createRequestId } from '../request-id'
import { copyDetection, emptySchedule, matchesSchedule, normalizeSchedules, period, useNormalGroupList } from '../schedules'
import { api, date, statusLabels } from '../api'
import { detectionMethodLabels, detectionMethodsOf, usesDetectionMethod } from '../types'
import type { PassiveRule, PassiveStatus, PassiveAccount, Account, Bank, Banks, Config, DetectionConfig, DetectionMethod, SchedulePlan, ScheduleStates, ErrorTrigger, Group, TriggerCode } from '../types'

const props = defineProps<{ config: Config; scheduleStates: ScheduleStates; revision: number; banks: Banks; keys: { id: string; name: string }[]; accounts: Account[]; groups: Group[]; selected: string[]; nextDue: number | null; scheduleError: string | null; busy: boolean; errorTrigger?: ErrorTrigger; pending?: string }>()
const emit = defineEmits<{ save: [config: Config]; run:[id:string]; downgrade:[]; bank: [operation: 'check' | 'apply' | 'rollback' | 'builtin']; error: [message: string] }>()

const uid = useId()
const id = (name: string) => `${uid}-${name}`

const sections = [
  { key: 'request', label: '检测请求', icon: SlidersHorizontal },
  { key: 'rules', label: '降智检测', icon: ShieldAlert },
  { key: 'actions', label: '降智处理', icon: UserX },
  { key: 'passive', label: '被动检测', icon: Activity },
  { key: 'trigger', label: '日志触发', icon: BellRing },
  { key: 'schedule', label: '定时检测', icon: CalendarClock },
  { key: 'bank', label: '指纹库', icon: Fingerprint },
  { key: 'backup', label: '配置备份', icon: DatabaseBackup },
]
const currentSection = defineModel<string>('section', { required: true })
const savebar = ref<HTMLElement>()
const panel = ref<HTMLElement>()
async function showSection(key: string) {
  editingId.value = null
  currentSection.value = key
  await nextTick()
  panel.value?.focus({ preventScroll: true })
  if (panel.value && savebar.value) {
    const overlap = savebar.value.getBoundingClientRect().bottom + 12 - panel.value.getBoundingClientRect().top
    if (overlap > 0) window.scrollBy({ top: -overlap, behavior: 'instant' })
  }
}

const defaultWs = () => ({ enabled: false, model: 'gpt-6.3-astra', topP: 0.98, consecutive: 2 })
function normalizeFilters(config: Config) {
  config.triggerWs ??= defaultWs()
  config.passive ??= {enabled:false, plans:[], groups:[], rules:['gpt-6.3-astra','gpt-6.2-astra','gpt-6.2-sol','gpt-6.1-sol'].map(model => {
    const target = model.endsWith('-astra') ? 0.98 : null
    return {model,safety:'auto',httpTopP:target,wsTopP:target}
  })}
  config.detectionMethod ??= 'fingerprint'
  config.triggerPlans ??= []
  config.triggerGroups ??= []
  config.skipDetectConfirm ??= false
  normalizeSchedules(config)
  for (const d of [config, ...config.schedules!.map(p => p.detection)]) {
    useNormalGroupList(d)
  }
}
const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value))
const aliasText = (config: DetectionConfig) => Object.entries(config.aliases).map(([a, b]) => `${a}=${b}`).join('\n')
const splitCodes = (text: string) => text.split(/[,，\s]+/).filter(Boolean)
const parseCodes = (text: string) => splitCodes(text).map(code => /^\d+$/.test(code) ? Number(code) : code)
const uniqueCodes = (codes: TriggerCode[]) => [...new Set(codes)]
function parseAliases(text: string): Record<string, string> | null {
  const mapping: Record<string, string> = {}
  for (const line of text.split('\n').filter(l => l.trim())) {
    const i = line.indexOf('=')
    if (i < 1 || !line.slice(i + 1).trim()) return null
    mapping[line.slice(0, i).trim()] = line.slice(i + 1).trim()
  }
  return mapping
}

const cfg = ref<Config>(clone(props.config))
normalizeFilters(cfg.value)
const passive = computed(() => cfg.value.passive!)
const observations = ref<PassiveStatus>({accounts:[], dropped:0})
const refreshing = ref(false)
const resetting = ref('')
const observedFilter = ref('')
const observedLimit = ref(30)
const accountNames = computed(() => new Map(props.accounts.map(a => [a.id, a.email || a.name])))
const observed = computed(() => observations.value.accounts.filter(a =>
  [a.accountId, a.model, a.requestId, accountNames.value.get(a.accountId)].join(' ').toLowerCase().includes(observedFilter.value.trim().toLowerCase())
).sort((a,b)=>Number(b.inScope)-Number(a.inScope)||b.at-a.at))
const safetyOptions = [
  {value:'auto',label:'自动（Safety 优先）'}, {value:'disabled',label:'为 false'},
  {value:'missing',label:'缺失'}, {value:'disabled_or_missing',label:'为 false 或缺失'}, {value:'off',label:'忽略'},
]
const sampleFields = [{key:'httpTopP',label:'HTTP top_p'},{key:'wsTopP',label:'WS top_p'}] as const
function setSample(rule:PassiveRule, key:'httpTopP'|'wsTopP', event:Event) {
  const input = event.target as HTMLInputElement
  rule[key] = input.value === '' ? null : input.valueAsNumber
}
async function addRule() {
  passive.value.rules.push({model:'',safety:'off',httpTopP:0.98,wsTopP:0.98})
  await nextTick()
  panel.value?.querySelector<HTMLInputElement>('.passive-rule:last-child input')?.focus()
}
const passiveError = computed(() => {
  const p = passive.value
  if (p.enabled && !p.rules.length) return '请添加至少一个检测模型。'
  const seen = new Set<string>()
  for (const rule of p.rules) {
    const id = rule.model.toLowerCase().replace(/^openai\//,'').replace(/:.*/,'').replace(/-fast$/,'')
    if (!id || /\s/.test(rule.model) || new TextEncoder().encode(rule.model).length>128) return '请填写有效的上游模型名。'
    if (seen.has(id)) return '模型重复，请合并 '+rule.model+' 的规则。'
    seen.add(id)
    if (rule.safety==='off' && rule.httpTopP==null && rule.wsTopP==null) return '请为 '+rule.model+' 设置至少一项检测内容。'
    if ([rule.httpTopP,rule.wsTopP].some(n=>n!=null && !(n>=0 && n<=1))) return 'top_p 须在 0–1 之间。'
  }
  if (p.enabled && !cfg.value.keyId) return '请先在「检测请求」中选择计量 Key。'
  return ''
})
function showMoreObservations(event:Event) {
  const list = event.currentTarget as HTMLElement
  if (observedLimit.value < observed.value.length && list.scrollHeight-list.scrollTop-list.clientHeight < 120) observedLimit.value+=30
}
watch(observedFilter,()=>{observedLimit.value=30; resetting.value=''})
const passiveReasons: Record<string,string> = {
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
watch(currentSection,key=>{ if(key==='passive') void refreshPassive() },{immediate:true})
const ws = computed(() => cfg.value.triggerWs!)
const confirmBeforeDetect = computed({ get: () => !cfg.value.skipDetectConfirm, set: on => { cfg.value.skipDetectConfirm = !on } })
const editingId = ref<string|null>(null)
const editing = computed(() => cfg.value.schedules?.find(p => p.id === editingId.value))
const planTab = ref('scope')
const planTabs = [{key:'scope', label:'时间与范围'}, {key:'request',label:'检测请求'}, {key:'rules',label:'降智检测'}, {key:'actions',label:'账户处理'}]
const section = computed(() => editing.value ? planTab.value : currentSection.value)
const params = computed(() => editing.value?.detection ?? cfg.value)
const methodOptions = (['fingerprint', 'audio'] as DetectionMethod[]).map(value => ({value, label: detectionMethodLabels[value]}))
const confirmationOptions = [{value: '', label: '不要求额外复检'}, ...methodOptions]
const selectedMethods = computed(() => detectionMethodsOf(params.value))
const fingerprintEnabled = computed(() => usesDetectionMethod(params.value, 'fingerprint'))
const audioEnabled = computed(() => usesDetectionMethod(params.value, 'audio'))
const confirmationMethod = computed({
  get: () => params.value.confirmationMethod ?? '',
  set: (value: DetectionMethod | '') => { params.value.confirmationMethod = value || undefined },
})
function setMethods(methods: DetectionMethod[]) {
  params.value.detectionMethod = methods[0]
  params.value.detectionMethods = methods.length > 1 ? methods : undefined
}
function toggleMethod(method: DetectionMethod) {
  const methods = selectedMethods.value
  if (!methods.includes(method)) setMethods([...methods, method])
  else if (methods.length > 1) setMethods(methods.filter(item => item !== method))
}
function moveMethod(index: number, shift: number) {
  const methods = [...selectedMethods.value]
  const target = index + shift
  if (target < 0 || target >= methods.length) return
  const [method] = methods.splice(index, 1)
  methods.splice(target, 0, method)
  setMethods(methods)
}
const aliases = ref(aliasText(cfg.value))
const planAliasText = ref(new Map<string,string>())
const activeAliases = computed({
  get: () => editing.value ? planAliasText.value.get(editing.value.id) ?? aliasText(params.value) : aliases.value,
  set(text:string) {
    if (!editing.value) { aliases.value = text; return }
    const p = editing.value
    planAliasText.value.set(p.id,text)
    const mapping = parseAliases(text)
    if (mapping) p.detection.aliases = mapping
  },
})
const pendingDelete = ref('')
const confirmDowngrade = ref(false)
function editPlan(p:SchedulePlan) {
  editingId.value=p.id
  planTab.value='scope'
  pendingDelete.value=''
}
function newPlan(from?:SchedulePlan) {
  const list=cfg.value.schedules ??= []
  const plan:SchedulePlan=from ? clone(from) : {
    id:'',name:`定时计划 ${list.length+1}`,priority:0,autoRestore:false,
    schedule:emptySchedule(),detection:copyDetection(cfg.value)
  }
  plan.id=createRequestId()
  if (from) plan.name=from.name.slice(0,59)+' 副本'
  else {
    plan.schedule.timezone=Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
    plan.detection.aliases=parseAliases(aliases.value) ?? plan.detection.aliases
  }
  plan.schedule.enabled=false
  list.push(plan)
  editPlan(plan)
}
function removePlan(id:string) {
  cfg.value.schedules=cfg.value.schedules?.filter(p=>p.id!==id)
  planAliasText.value.delete(id)
  pendingDelete.value=''
}
function copyGlobal() {
  const p=editing.value
  if(!p) return
  const mapping=parseAliases(aliases.value)
  if(!mapping){ emit('error','请先修正全局模型别名'); return }
  p.detection=copyDetection(cfg.value)
  p.detection.aliases=mapping
  planAliasText.value.delete(p.id)
}
const scopeLabel = (p:SchedulePlan) => p.schedule.scope==='ids' ? '固定账户' :
  p.schedule.filter.groups.map(id=>groupOptions.value.find(g=>g.value===id)?.label ?? id).join('、') || '全部分组'
const preview = computed(() => props.accounts.filter(a=>editing.value && matchesSchedule(a,editing.value.schedule)))
const storage = (bank:Bank) => {
  if (!bank.storedBytes) return bank.chunks ? '旧版存储' : '内置库 · 不占用在线存储'
  const capacity=props.banks.capacityBytes || 16777216
  return `${(bank.storedBytes/1048576).toFixed(2)} / ${capacity/1048576} MiB · ${(bank.storedBytes*100/capacity).toFixed(1)}%`
}
watch(editingId,()=>{ models.value=[]; rulesNotice.value='' })
const codesText = ref(cfg.value.triggerErrorCodes.join(', '))
const models = ref<string[]>([])
const loadingModels = ref(false)
const configFile = ref<HTMLInputElement>()
const importing = ref(false)
const fileNotice = ref('')
const rulesNotice = ref('')
const exportedJson = ref('')
const exportedField = ref<HTMLTextAreaElement>()
const showModels = ref(false)
watch(codesText, text => { cfg.value.triggerErrorCodes = parseCodes(text) }, { flush: 'sync' })

// Dirty tracking: compare what save() would send with the saved config,
// using sorted keys so key order from imports does not matter.
const stable = (value: unknown) => JSON.stringify(value, (_key, v) => v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)) : v)
function snapshot(config: Config, aliasMap: Record<string, string>) {
  const c = clone(config)
  normalizeFilters(c)
  c.aliases = aliasMap
  c.triggerErrorCodes = uniqueCodes(c.triggerErrorCodes)
  // Order of these lists carries no meaning; ignore it for change detection.
  for (const list of [c.degradedModels, c.triggerPlans, c.triggerGroups, c.passive!.plans, c.passive!.groups, c.schedule.filter.plans, c.schedule.filter.groups]) list.sort()
  for (const d of [c, ...c.schedules!.map(p => p.detection)]) d.normalGroupIds!.sort()
  return stable(c)
}
const savedSnapshot = computed(() => snapshot(props.config, props.config.aliases))
const dirty = computed(() => {
  const mapping = parseAliases(aliases.value)
  return !mapping || Array.from(planAliasText.value.values()).some(v=>!parseAliases(v)) || snapshot(cfg.value, mapping) !== savedSnapshot.value
})

type NumberKey = 'challengesPerRound' | 'maxOutputTokens' | 'timeoutSeconds' | 'maxConcurrency' | 'lowConfidencePercent' | 'degradedPercent' | 'confirmationRounds' | 'lowConfidenceRetries' | 'failureRetries' | 'retryDelaySeconds' | 'retentionPerAccount' | 'triggerCooldownMinutes' | 'updateIntervalHours'
interface NumberField { key: NumberKey; label: string; min: number; max?: number; step?: number; help: string; detail?: string }
function number(event:Event,key:NumberKey) {
  const n=Number((event.target as HTMLInputElement).value)
  if (key==='retentionPerAccount'||key==='triggerCooldownMinutes'||key==='updateIntervalHours') cfg.value[key]=n
  else params.value[key]=n
}
function numericValue(key:NumberKey) {
  return key==='retentionPerAccount'||key==='triggerCooldownMinutes'||key==='updateIntervalHours' ? cfg.value[key] : params.value[key]
}
const requestNumbers: NumberField[] = [
  { key: 'challengesPerRound', label: '每轮挑战数', min: 1, max: 3, step: 1, help: '默认 1。设为 3 时每轮 3 个回答，才有 lm-detector 校准置信度；1–2 只给排名。',
    detail: 'lm-detector 只为每轮 3 个有效回答校准置信度。挑战数小于 3 时，只按最高候选是否在降级名单内并连续确认轮数判定，概率阈值与低置信度复测不生效。挑战数为 3 时每轮请求量与 Key 用量约为 3 倍；失败重试按单个挑战计。' },
  { key: 'maxOutputTokens', label: '输出 token 上限', min: 512, max: 16384, help: '范围 512–16384。' },
  { key: 'timeoutSeconds', label: '单次请求超时（秒）', min: 0, step: 1, help: '默认 120 秒，0 表示仅受宿主调用预算限制。',
    detail: '执行时会提前预留校验和保存时间；页面即时执行预算为 170 秒，后台维护预算为 180 秒，默认 120 秒请求可完整等待，更长请求仍受本次剩余预算约束。预算内收到的部分正文通过样本校验后可接纳；仅推理内容不能作为样本。' },
  { key: 'maxConcurrency', label: '并行检测数（批内同时探测账户数）', min: 1, max: 16, step: 1, help: '默认 4，最多 16；过大可能触发计量 Key 限流。',
    detail: '同一后台回调内最多并行检测的账户数，可提升批量检测整体速度；宿主限制单次回调最多 16 路并发流，过大也可能触发计量 Key 限流而浪费重试。' },
]
const ruleNumbers: NumberField[] = [
  { key: 'lowConfidencePercent', label: '低置信度复测阈值（%）', min: 0, max: 100, step: 0.1, help: '最高候选概率低于此值时自动复测。' },
  { key: 'degradedPercent', label: '降智判定阈值（%）', min: 0, max: 100, step: 0.1, help: '命中降级名单且概率达到此值即判定降智。' },
  { key: 'confirmationRounds', label: '连续确认轮数', min: 1, max: 5, help: '每种方法独立计算连续命中轮数（1–5）。' },
  { key: 'lowConfidenceRetries', label: '低置信度额外复测次数', min: 0, max: 5, help: '低置信度时最多追加的复测次数（0–5）。' },
  { key: 'failureRetries', label: '失败后重试（次）', min: 0, max: 99, step: 1, help: '每轮采样失败后额外重试 0–99 次，默认 4；0 表示只请求一次。认证、权限、参数拒绝也计入。' },
  { key: 'retentionPerAccount', label: '每账号保留检测记录数', min: 1, max: 100, help: '每个账户只保留最近 N 条检测记录（1–100），超出的旧记录在提交检测、保存参数和后台维护时清理。' },
  { key: 'retryDelaySeconds', label: '复测与失败重试间隔（秒）', min: 0, max: 3600, help: '最短间隔为 0–3600 秒。设为 0 时，时间预算充足即可连续执行。' },
]
const visibleRules = computed(()=>ruleNumbers.filter(f=>(!editing.value || f.key!=='retentionPerAccount') &&
  (fingerprintEnabled.value || !['lowConfidencePercent','degradedPercent','lowConfidenceRetries'].includes(f.key))))
const commonRequestNumbers = requestNumbers.filter(f => ['timeoutSeconds', 'maxConcurrency'].includes(f.key))

const keyOptions = computed(() => props.keys.map(k => ({ value: k.id, label: k.name })))
const modelOptions = computed(() => models.value.map(m => ({ value: m, label: m })))
const effortOptions = ['', 'none', 'minimal', 'low', 'medium', 'high', 'xhigh'].map(s => ({ value: s, label: s || '不传递' }))
const groupChoices = computed(() => props.groups.map(g => ({ value: g.id, label: g.name })))
const pendingOptions = computed(() => [{ value: '', label: '不移组（默认）' }, ...groupChoices.value])
const targetOptions = computed(() => [{ value: '', label: editing.value ? '不使用' : '不使用（隐藏移入降智按钮）' }, ...groupChoices.value])
// The 日志触发 section has no plan open, so params is the global config there.
const normalSelection = computed({
  get: () => params.value.normalGroupIds ?? [],
  set: (ids: string[]) => { params.value.normalGroupIds = ids },
})
// A selected group that was deleted in the host still needs a tag so it can be removed.
const normalOptions = computed(() => [...groupChoices.value, ...normalSelection.value
  .filter(id => !props.groups.some(g => g.id === id))
  .map(id => ({ value: id, label: `已删除的分组 ${id}` }))])
const ruleOptions = [{ value: 'degraded_model', label: '出现降级模型' }, { value: 'target_mismatch', label: '与目标模型不匹配' }]
const targetModel = computed(() => params.value.aliases?.[params.value.requestModel] || params.value.requestModel)
const targetInBank = computed(() => props.banks.active.models.some(m => m.id === targetModel.value))
const groupOptions = computed(() => [{ value: '__ungrouped__', label: '未分组' }, ...groupChoices.value])
const planOptions = computed(() => Array.from(new Set(props.accounts.map(a => a.planType || 'unknown'))).sort().map(p => ({ value: p, label: p })))
const statusOptions = [{ value: '', label: '全部已启用状态' }, ...Object.entries(statusLabels).map(([value, label]) => ({ value, label }))]
const kindOptions = [{ value: 'interval', label: '固定间隔' }, { value: 'daily', label: '每日时刻' }]
const scopeOptions = [{ value: 'filter', label: '动态匹配筛选条件' }, { value: 'ids', label: '固定账户列表' }]
const rejectedOptions = [{ value: 'continue', label: '保留账户调度，下次继续自动检测' }, { value: 'disable', label: '停止该账户调度' }]

// Degraded-model chips grouped by family; selections missing from the
// active bank stay visible so they can be removed before saving.
const familyNames: Record<string, string> = { gpt: 'GPT', claude: 'Claude', gemini: 'Gemini', grok: 'Grok', deepseek: 'DeepSeek', qwen: 'Qwen' }
const modelFamilies = computed(() => {
  const families = new Map<string, { value: string; label: string }[]>()
  for (const m of props.banks.active.models) {
    const family = m.family || 'other'
    if (!families.has(family)) families.set(family, [])
    families.get(family)!.push({ value: m.id, label: m.label })
  }
  const known = new Set(props.banks.active.models.map(m => m.id))
  const missing = params.value.degradedModels.filter(m => !known.has(m))
  return [
    ...[...families].map(([family, list]) => ({ family, name: familyNames[family] || family, models: list, missing: false })),
    ...(missing.length ? [{ family: '__missing__', name: '不在当前库', models: missing.map(m => ({ value: m, label: m })), missing: true }] : []),
  ]
})
const toggleModel = (model: string, checked: boolean) => {
  params.value.degradedModels = checked ? [...params.value.degradedModels, model] : params.value.degradedModels.filter(x => x !== model)
}

watch(() => cfg.value.triggerPendingGroupId, group => {
  if (!group) cfg.value.triggerAutoRestore = false
})
const restoreError = computed(() => {
  const c = cfg.value
  if (!c.triggerAutoRestore) return ''
  const normal = c.normalGroupIds ?? []
  if (!normal.length) return '请选择未降智后移回的正常分组'
  if (normal.some(g => [c.triggerPendingGroupId, c.targetGroupId].includes(g))) return '正常分组须与待测试、降智目标分组不同'
  return ''
})
const invalidCodes = computed(() => splitCodes(codesText.value).filter(code => /^\d+$/.test(code)
  ? Number(code) < 100 || Number(code) > 599
  : !/^[a-zA-Z][a-zA-Z0-9_.-]{0,95}$/.test(code)))
const triggerState = computed(() => {
  const t = props.errorTrigger
  if (!t) return null
  const labels = [...t.codes, ...(t.ws ? [`WS top_p=${t.ws.topP}`] : [])]
  return t.enabled && labels.length ? { tone: 'tone-success', text: `监听中 · ${labels.join(', ')}` } : { tone: 'tone-neutral', text: '未开启' }
})

const bankMeta = computed(() => [
  { label: '检测器 SHA-256', value: props.banks.active.commit, mono: true },
  { label: 'SHA-256', value: props.banks.active.hash, mono: true },
  { label: '建库时间', value: date(props.banks.active.builtAt), mono: false },
  { label: '候选模型', value: `${props.banks.active.models.length} 个`, mono: false },
  { label: '最近检查', value: date(props.banks.update.checkedAt), mono: false },
  { label: 'lm-detector 提交', value: props.banks.engineCommit, mono: true },
])

function useDefaults() {
  if(editing.value){
    Object.assign(params.value,{lowConfidencePercent:20,degradedPercent:90,confirmationRounds:1,lowConfidenceRetries:1,failureRetries:4,requestRejectedAction:'continue',retryDelaySeconds:10})
    rulesNotice.value='已填入当前计划的默认检测参数。'
    return
  }
  Object.assign(cfg.value, { lowConfidencePercent: 20, degradedPercent: 90, confirmationRounds: 1, lowConfidenceRetries: 1, failureRetries: 4, requestRejectedAction: 'continue', retryDelaySeconds: 10, retentionDays: 3, retentionPerAccount: 10, triggerCooldownMinutes: 30, triggerWs: defaultWs(), triggerPendingGroupId: '', triggerAutoRestore: false })
  codesText.value = 'server_is_overloaded'
  rulesNotice.value = '已填入默认规则，失败重试 4 次、请求拒绝后保留调度、监听过载错误码、冷却 30 分钟、检测前不移组。保存后生效。'
}
function exportConfig() {
  const data = { format: 'modeltrace-health-config', version: 1, pluginId: 'personal.modeltrace-health', config: props.config }
  const pretty = JSON.stringify(data, null, 2) + '\n'
  exportedJson.value = new Blob([pretty]).size > 250000 ? JSON.stringify(data) : pretty
  // RS embeds this page with sandbox="allow-scripts", which blocks downloads.
  // Always expose the JSON so backup also works inside that isolated frame.
  if (window.top === window) {
    const url = URL.createObjectURL(new Blob([exportedJson.value], { type: 'application/json' }))
    const link = document.createElement('a'); link.href = url; link.download = 'modeltrace-health-config.json'; link.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
  }
  fileNotice.value = '已导出当前已保存的参数；可复制下方 JSON 并保存为 modeltrace-health-config.json。'
}
async function copyConfig() {
  try {
    if (navigator.clipboard) { await navigator.clipboard.writeText(exportedJson.value) }
    else { exportedField.value?.select(); if (!document.execCommand('copy')) throw new Error('copy failed') }
    fileNotice.value = '配置已复制，请保存为 modeltrace-health-config.json。'
  } catch {
    exportedField.value?.select()
    fileNotice.value = '请复制已选中的 JSON，并保存为 modeltrace-health-config.json。'
  }
}
async function importConfig(event: Event) {
  const input = event.target as HTMLInputElement, file = input.files?.[0]
  if (!file) return
  importing.value = true; fileNotice.value = ''
  try {
    if (file.size > 250000) throw new Error('配置文件不能超过250KB')
    const data = JSON.parse(await file.text())
    if (!data || typeof data !== 'object' || Array.isArray(data)) throw new Error('配置文件须为JSON对象')
    const wrapped = Object.hasOwn(data, 'format')
    if (wrapped && (data.format !== 'modeltrace-health-config' || data.version !== 1 || data.pluginId !== 'personal.modeltrace-health')) throw new Error('配置文件类型或版本不受支持')
    const result = await api.previewConfig(wrapped ? data.config : data)
    planAliasText.value.clear()
    cfg.value = result.config
    normalizeFilters(cfg.value)
    aliases.value = aliasText(cfg.value)
    codesText.value = cfg.value.triggerErrorCodes.join(', ')
    fileNotice.value = '配置已载入表单，请核对计量 Key、目标分组和定时范围，再保存。'
  } catch (e) { emit('error', (e as Error).message) }
  finally { importing.value = false; input.value = '' }
}
async function fetchModels() {
  loadingModels.value = true
  try { models.value = (await api.models(params.value.keyId)).models } catch (e) { emit('error', (e as Error).message) } finally { loadingModels.value = false }
}
function save() {
  for (const p of cfg.value.schedules ?? []) {
    if (!parseAliases(planAliasText.value.get(p.id) ?? '')) {
      currentSection.value='schedule'; editPlan(p); planTab.value='rules'
      emit('error','请修正计划的模型别名，每行一条 请求名称=指纹库模型ID');return
    }
  }
  if (passiveError.value) {
    showSection('passive')
    emit('error',passiveError.value)
    return
  }
  const { model, topP, consecutive } = ws.value
  if (!model || /\s/.test(model) || new TextEncoder().encode(model).length > 128 ||
      !Number.isFinite(topP) || topP < 0 || topP > 1 ||
      !Number.isInteger(consecutive) || consecutive < 1 || consecutive > 100) {
    showSection('passive')
    emit('error', '请检查 WS 监测模型、触发 top_p（0–1）和连续命中次数（1–100）。')
    return
  }
  if (restoreError.value) { showSection('trigger'); emit('error', restoreError.value); return }
  if (invalidCodes.value.length) { showSection('trigger'); emit('error', `无效触发错误码 · ${invalidCodes.value.join('、')}`); return }
  const mapping = parseAliases(aliases.value)
  if (!mapping) { showSection('rules'); emit('error', '模型别名每行须为 请求名称=指纹库模型ID'); return }
  cfg.value.aliases = mapping
  cfg.value.triggerErrorCodes = uniqueCodes(cfg.value.triggerErrorCodes)
  emit('save', clone(cfg.value))
}
</script>

<template>
  <form class="settings" @submit.prevent="save">
    <header ref="savebar" class="savebar" :class="{ floating: dirty }">
      <div class="savebar-text">
        <h2>检测参数</h2>
        <p>手动、被动触发与日志触发使用全局参数。定时计划独立配置，保存后用于新任务。</p>
      </div>
      <div class="savebar-actions">
        <span class="save-state" aria-live="polite"><Transition name="ui-fade" mode="out-in"><span v-if="dirty" key="dirty" class="pill dot tone-warning">有未保存的修改</span><span v-else key="saved" class="saved"><Check :size="14" aria-hidden="true" />已保存</span></Transition></span>
        <ZButton type="primary" :loading="pending==='save'" :disabled="busy || importing" @click="save"><template #icon><Save :size="15" /></template>保存全部参数</ZButton>
      </div>
    </header>

    <nav class="section-nav" aria-label="参数分区">
      <button v-for="item in sections" :key="item.key" type="button" :class="item.key"
        :aria-controls="id('panel')"
        :aria-current="currentSection === item.key ? 'location' : undefined"
        @click="showSection(item.key)">
        <span class="panel-icon"><component :is="item.icon" :size="15" aria-hidden="true" /></span>{{ item.label }}
      </button>
    </nav>
    <div :id="id('panel')" class="section-list">
    <div v-if="cfg.triggerPaused" class="notice tone-warning block">
      <TriangleAlert :size="15" /><span>主动 top_p 已移至被动检测。日志触发和被动复测已暂停，规则仍保留。请核对主动方法、账户处理与计划。</span>
      <ZButton size="small" @click="cfg.triggerPaused=false">保存后恢复触发</ZButton>
    </div>
    <section v-if="currentSection==='schedule' && !editing" ref="panel" class="panel schedule" tabindex="-1" :aria-labelledby="id('schedule')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><CalendarClock :size="17" /></span><div><h3 :id="id('schedule')">定时检测</h3>
          <p>已启用 {{ cfg.schedules?.filter(p=>p.schedule.enabled).length }} 个计划 · 下次执行 {{ date(nextDue) }}</p>
        </div></div>
        <ZButton type="primary" @click="newPlan()">新建计划</ZButton>
      </div>
      <p class="help">计划独立保存检测参数。多个计划同时命中时，优先级数字大的先执行，同级按列表顺序执行。已停用的账户会跳过。</p>
      <div v-if="!cfg.schedules?.length" class="plan-empty">
        <CalendarClock :size="28" /><strong>还没有定时计划</strong>
        <p>可为正常组设置每小时巡检，为降智组设置每日复测。</p>
      </div>
      <article v-for="p in cfg.schedules" :key="p.id" class="plan-card" :aria-label="p.name">
        <div class="plan-line">
          <strong>{{ p.name }}</strong>
          <span class="pill tone-neutral">优先级 {{ p.priority }}</span>
          <ZSwitch v-model="p.schedule.enabled" :label="p.schedule.enabled?'已启用':'已停用'" />
        </div>
        <div class="plan-line">
          <span>{{ scopeLabel(p) }}</span><span>{{ period(p) }}</span>
          <span class="pill tone-primary">{{ detectionMethodsOf(p.detection).map(m => detectionMethodLabels[m]).join(' → ') }}</span>
          <span v-if="p.autoRestore" class="pill tone-success">正常后自动移回</span>
        </div>
        <div class="plan-line help">
          <span>当前匹配 {{ accounts.filter(a=>matchesSchedule(a,p.schedule)).length }} 个账户</span>
          <span>上次执行 {{ date(scheduleStates[p.id]?.lastRunAt) }}</span>
          <span>下次执行 {{ date(scheduleStates[p.id]?.nextDue) }}</span>
        </div>
        <div v-if="scheduleStates[p.id]?.lastRunAt" class="help">
          上次匹配 {{ scheduleStates[p.id].matched }} · 提交 {{ scheduleStates[p.id].submitted }} · 已有任务 {{ scheduleStates[p.id].busy }} · 重叠跳过 {{ scheduleStates[p.id].overlap }}
        </div>
        <div v-if="scheduleStates[p.id]?.error" class="notice tone-danger block">{{ scheduleStates[p.id].error }}</div>
        <div class="plan-line">
          <ZButton size="small" :disabled="dirty || busy || !p.detection.keyId" :loading="pending===`run:${p.id}`" @click="emit('run',p.id)">立即执行</ZButton>
          <ZButton size="small" @click="editPlan(p)">编辑</ZButton>
          <ZButton size="small" @click="newPlan(p)">复制</ZButton>
          <ZButton v-if="pendingDelete!==p.id" size="small" @click="pendingDelete=p.id">删除</ZButton>
          <template v-else>
            <span class="text-danger" role="status">已提交的任务会继续执行。</span>
            <ZButton size="small" type="danger" variant="plain" @click="removePlan(p.id)">确认删除</ZButton>
            <ZButton size="small" @click="pendingDelete=''">取消</ZButton>
          </template>
        </div>
      </article>
      <p v-if="dirty" class="help">保存全部参数后可立即执行。立即执行不会改变下次定时时间。</p>
    </section>

    <div v-if="editing" class="panel schedule plan-toolbar">
      <div class="plan-line">
        <ZButton size="small" variant="text" @click="editingId=null"><template #icon><ChevronLeft :size="15" /></template>返回计划列表</ZButton>
        <strong>{{ editing.name || '未命名计划' }}</strong>
        <ZButton size="small" @click="copyGlobal">从全局复制检测参数</ZButton>
      </div>
      <div class="plan-tabs" role="group" aria-label="计划设置分区">
        <button v-for="item in planTabs" :key="item.key" class="plan-tab" type="button" :aria-pressed="planTab===item.key" @click="planTab=item.key">{{ item.label }}</button>
      </div>
    </div>
    <section v-if="editing && section==='scope'" class="panel schedule">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><Clock :size="17" /></span><h3>时间与范围</h3></div>
        <ZSwitch v-model="editing.schedule.enabled" label="开启定时检测" />
      </div>
      <div class="grid">
        <div class="field"><span class="field-label">计划名称</span><ZInput v-model="editing.name" aria-label="计划名称" /></div>
        <div class="field"><label class="field-label" :for="id('priority')">优先级</label><input :id="id('priority')" v-model.number="editing.priority" type="number" min="0" max="4294967295" class="control" /></div>
      </div>
      <div class="subhead">执行周期</div>
      <div class="grid">
        <div class="field"><span class="field-label">定时方式</span><ZSelect v-model="editing.schedule.kind" :options="kindOptions" aria-label="定时方式" /></div>
        <div v-if="editing.schedule.kind === 'interval'" class="field"><label class="field-label" :for="id('interval')">间隔（分钟）</label><input :id="id('interval')" v-model.number="editing.schedule.intervalMinutes" class="control" type="number" min="1" max="43200"></div>
        <div v-else class="field"><label class="field-label" :for="id('time')">每日时间</label><input :id="id('time')" v-model="editing.schedule.time" class="control" type="time" required></div>
        <div class="field"><span class="field-label">时区（IANA）</span><ZInput v-model="editing.schedule.timezone" placeholder="Asia/Shanghai" aria-label="时区" /></div>
      </div>
      <div class="subhead">检测范围</div>
      <div class="grid">
        <div class="field"><span class="field-label">账户范围</span><ZSelect v-model="editing.schedule.scope" :options="scopeOptions" aria-label="定时账户范围" /></div>
        <template v-if="editing.schedule.scope === 'filter'">
          <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="editing.schedule.filter.plans" multiple clearable collapse-tags :options="planOptions" placeholder="全部订阅" aria-label="定时订阅筛选" /></div>
          <div class="field"><span class="field-label">账户状态</span><ZSelect v-model="editing.schedule.filter.status" :options="statusOptions" aria-label="定时状态筛选" /></div>
          <div class="field"><span class="field-label">分组</span><ZSelect v-model="editing.schedule.filter.groups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="定时分组筛选" /></div>
          <div class="field"><span class="field-label">账户关键词</span><ZInput v-model="editing.schedule.filter.keyword" placeholder="名称、邮箱或ID" aria-label="定时关键词" /></div>
        </template>
        <div v-else class="field span-all">
          <div class="field-row">
            <label class="field-label" :for="id('ids')">固定账户列表</label>
            <span class="pill tone-neutral">已保存 {{ editing.schedule.accountIds.length }} 个账户</span>
            <ZButton size="small" :disabled="!selected.length" @click="editing.schedule.accountIds = [...selected]">使用账户页所选（{{ selected.length }}）</ZButton>
          </div>
          <textarea :id="id('ids')" class="control mono" :value="editing.schedule.accountIds.join('\n')" rows="3" placeholder="每行一个账户ID" spellcheck="false" @input="editing.schedule.accountIds = ($event.target as HTMLTextAreaElement).value.split(/\s+/).filter(Boolean)" />
        </div>
      </div>
      <details class="plan-preview disclosure">
        <summary>预览匹配账户（{{ preview.length }}）</summary>
        <div v-for="a in preview" :key="a.id">{{ a.email || a.name }} · {{ a.id }}</div>
      </details>
      <span class="help">动态范围在每次执行时重新匹配，每次最多提交 500 个已启用的 OpenAI 账户。</span>
      <span v-if="preview.length>500" class="notice tone-warning block">匹配超过 500 个账户，请缩小范围。</span>
    </section>

    <!-- 1. Request -->
    <section v-if="section === 'request'" ref="panel" class="panel request" tabindex="-1" :aria-labelledby="id('request')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><SlidersHorizontal :size="17" /></span><div><h3 :id="id('request')">检测请求</h3><p>发送探测请求所用的 Key、模型与生成参数。</p></div></div>
      </div>
      <div v-if="!editing" class="field confirm-switch">
        <ZSwitch v-model="confirmBeforeDetect" label="手动检测前弹出确认窗口" />
        <span class="help">关闭后，点击「检测」或「检测所选」会直接加入检测队列。</span>
      </div>
      <div class="grid">
        <div class="field"><span class="field-label">计量 Key</span><ZSelect v-model="params.keyId" :options="keyOptions" placeholder="选择已有 Key" aria-label="计量Key" /></div>
        <div v-if="audioEnabled" class="field">
          <span class="field-label">请求模型</span>
          <strong class="mono">gpt-6.3-astra</strong>
          <span class="help">音频检测固定使用此模型和 10 ms 的 demo.wav。</span>
        </div>
        <template v-if="fingerprintEnabled">
          <div class="field"><label class="field-label" :for="id('model')">请求模型</label><ZInput :id="id('model')" v-model="params.requestModel" placeholder="gpt-6.1-sol" aria-label="请求模型" /></div>
          <div class="field">
            <span class="field-label">从模型目录选择</span>
            <div class="inline-control"><ZSelect v-model="params.requestModel" :options="modelOptions" placeholder="先读取，或直接手动输入" aria-label="模型目录" /><ZButton :disabled="!params.keyId" :loading="loadingModels" @click="fetchModels"><template #icon><RefreshCw :size="14" /></template>读取</ZButton></div>
          </div>
          <div class="field">
            <label class="field-label" :for="id('temperature')">temperature</label>
            <input :id="id('temperature')" class="control" :value="params.temperature ?? ''" type="number" min="0" max="2" step="0.1" placeholder="模型默认" :aria-describedby="id('temperature-help')" @input="params.temperature = ($event.target as HTMLInputElement).value === '' ? null : Number(($event.target as HTMLInputElement).value)">
            <span :id="id('temperature-help')" class="help">0–2，留空使用模型默认值。</span>
          </div>
          <div class="field"><span class="field-label">推理强度</span><ZSelect v-model="params.reasoningEffort" :options="effortOptions" aria-label="推理强度" /></div>
        </template>
        <div v-for="f in (fingerprintEnabled ? requestNumbers : commonRequestNumbers)" :key="f.key" class="field">
          <label class="field-label" :for="id(f.key)">{{ f.label }}</label>
          <input :id="id(f.key)" class="control" type="number" :min="f.min" :max="f.max" :step="f.step" :value="numericValue(f.key)" :aria-describedby="id(`${f.key}-help`)" @input="number($event, f.key)">
          <span :id="id(`${f.key}-help`)" class="help" :class="{ detail: f.detail }" :title="f.detail">{{ f.help }}<Info v-if="f.detail" :size="12" class="help-icon" /></span>
        </div>
      </div>
    </section>

    <!-- 2. Verdict rules -->
    <section v-if="section === 'rules'" ref="panel" class="panel rules" tabindex="-1" :aria-labelledby="id('rules')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><ShieldAlert :size="17" /></span><div><h3 :id="id('rules')">降智检测</h3><p>每次检测按顺序执行所有已启用的方法。</p></div></div>
        <div class="panel-actions"><ZButton :disabled="busy" title="阈值 20% / 90%，确认 1 轮，复测 1 次，失败重试 4 次，保留账户调度，间隔 10 秒，监听过载错误码" @click="useDefaults"><template #icon><RotateCcw :size="14" /></template>使用默认规则</ZButton></div>
      </div>
      <div v-if="rulesNotice" class="notice tone-info block" role="status"><Info :size="15" /><span>{{ rulesNotice }}</span></div>

      <div class="field rule-field detection-method-field">
        <span :id="id('method')" class="field-label">检测方法</span>
        <div class="method-toggle" role="group" :aria-labelledby="id('method')">
          <button v-for="option in methodOptions" :key="option.value" type="button"
            :aria-pressed="selectedMethods.includes(option.value)"
            :disabled="selectedMethods.length === 1 && selectedMethods[0] === option.value"
            @click="toggleMethod(option.value)">{{ option.label }}</button>
        </div>
        <span v-if="fingerprintEnabled" class="help">指纹检测发送数字挑战，使用当前指纹库分析模型输出。</span>
        <span v-if="audioEnabled" class="help">固定发送 10 ms 的 demo.wav。完整回复 NONE 或明确拒绝音频计为命中。AUDIO 和 audio_too_short 判为未命中。</span>
      </div>

      <div v-if="selectedMethods.length > 1" class="field rule-field">
        <span :id="id('method-order')" class="field-label">检测顺序</span>
        <ol class="method-order" :aria-labelledby="id('method-order')">
          <li v-for="(method, index) in selectedMethods" :key="method">
            <span>{{ index + 1 }}. {{ detectionMethodLabels[method] }}</span>
            <ZButton size="small" :disabled="index === 0" :aria-label="'上移' + detectionMethodLabels[method]" @click="moveMethod(index, -1)"><ArrowUp :size="14" /></ZButton>
            <ZButton size="small" :disabled="index === selectedMethods.length - 1" :aria-label="'下移' + detectionMethodLabels[method]" @click="moveMethod(index, 1)"><ArrowDown :size="14" /></ZButton>
          </li>
        </ol>
      </div>

      <div class="field rule-field">
        <span class="field-label">确认降智前的复检方法</span>
        <ZSelect v-model="confirmationMethod" :options="confirmationOptions" aria-label="确认降智前的复检方法" />
        <span class="help">任一方法命中连续确认轮数后，按需发起独立复检。只有指定方法也命中才确认降智。未指定复检时，任一方法命中即确认。</span>
      </div>

      <div v-if="fingerprintEnabled" class="field rule-field">
        <span :id="id('rule')" class="field-label">降智判定规则</span>
        <ZSegmented v-model="params.degradeRule" :options="ruleOptions" :aria-labelledby="id('rule')" aria-label="降智判定规则" />
        <span v-if="params.degradeRule === 'degraded_model'" class="help">最高候选出现在下方降级模型名单中即视为降智；请求模型本身在名单内时不判定。</span>
        <span v-else class="help">最高候选与目标模型 <b class="mono">{{ targetModel }}</b> 不一致即视为降智（目标模型为请求模型经别名映射后的结果，需在当前指纹库内）。
          <b v-if="!targetInBank" class="text-danger">当前目标模型不在指纹库中，请在别名中映射到库内模型。</b></span>
      </div>

      <div v-if="fingerprintEnabled && params.degradeRule === 'degraded_model'" class="models" role="group" :aria-labelledby="id('models')">
        <div class="models-head">
          <span :id="id('models')" class="field-label">降级模型名单</span>
          <span class="pill" :class="params.degradedModels.length ? 'tone-primary' : 'tone-danger'">已选 {{ params.degradedModels.length }} / {{ banks.active.models.length }}</span>
          <span class="help">点选即可加入或移出名单，至少选择 1 个。</span>
        </div>
        <div v-for="fam in modelFamilies" :key="fam.family" class="family">
          <span class="family-name" :class="{ 'text-warning': fam.missing }">{{ fam.name }}</span>
          <div class="chips">
            <label v-for="m in fam.models" :key="m.value" class="chip" :class="{ on: params.degradedModels.includes(m.value), missing: fam.missing }" :title="fam.missing ? '当前指纹库不存在此模型，保存前请移出' : m.value">
              <input type="checkbox" class="visually-hidden" :checked="params.degradedModels.includes(m.value)" @change="toggleModel(m.value, ($event.target as HTMLInputElement).checked)">
              <span class="tick"><Check v-if="params.degradedModels.includes(m.value)" :size="10" :stroke-width="3.5" /></span>{{ m.label }}
            </label>
          </div>
        </div>
      </div>

      <div class="grid">
        <div v-for="f in visibleRules" :key="f.key" class="field">
          <label class="field-label" :for="id(f.key)">{{ f.label }}</label>
          <input :id="id(f.key)" class="control" type="number" :min="f.min" :max="f.max" :step="f.step" :value="numericValue(f.key)" :aria-describedby="id(`${f.key}-help`)" @input="number($event, f.key)">
          <span :id="id(`${f.key}-help`)" class="help">{{ f.help }}</span>
        </div>
        <div class="field span-all">
          <span class="field-label">请求被拒绝后的处理</span>
          <ZSelect v-model="params.requestRejectedAction" :options="rejectedOptions" aria-label="请求被拒绝后的处理" />
          <span class="help">认证、Key 权限或模型参数被拒绝且失败重试耗尽后生效。保留调度时，已启用的定时或日志触发可在下次继续检测；停止调度后需在宿主手动恢复。此项独立于确认降智后的处理。</span>
        </div>
        <div v-if="fingerprintEnabled" class="field span-all">
          <label class="field-label" :for="id('aliases')">模型别名</label>
          <textarea :id="id('aliases')" v-model="activeAliases" class="control mono" rows="3" placeholder="my-luna=gpt-5.6-luna" spellcheck="false" :aria-describedby="id('aliases-help')" />
          <span :id="id('aliases-help')" class="help">每行一条：请求名称=指纹库模型ID，用于自定义请求模型名映射到指纹库模型。</span>
        </div>
      </div>
    </section>

    <!-- 3. Actions after confirmation -->
    <section v-if="section === 'actions'" ref="panel" class="panel actions" tabindex="-1" :aria-labelledby="id('actions')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><UserX :size="17" /></span><div><h3 :id="id('actions')">确认降智后的处理</h3><p>达到确认轮数后自动执行；两项可同时开启，分别执行。</p></div></div>
      </div>
      <div class="options">
        <div class="option" :class="{ on: params.autoDisable }">
          <div class="option-main">
            <ZSwitch v-model="params.autoDisable" label="确认降智后自动关闭该账户调度" />
            <span class="help option-help">账户停止接收调度，需由管理员在宿主中手动恢复。</span>
          </div>
        </div>
        <div class="option" :class="{ on: params.autoMoveGroup }">
          <div class="option-main">
            <ZSwitch v-model="params.autoMoveGroup" label="确认降智后移入指定分组" />
            <span class="help option-help">把账户移入目标分组，便于集中隔离与复查。</span>
          </div>
        </div>
      </div>
      <div class="normal-group">
        <span class="field-label">降智目标分组</span>
        <ZSelect v-model="params.targetGroupId" class="normal-select" :options="targetOptions" placeholder="选择已有分组" aria-label="降智目标分组" />
        <span class="help">{{ editing ? '本计划确认降智后的移组目标。' : '供「移入降智」按钮和自动移组使用。关闭自动移组时仍可手动移入。' }}</span>
      </div>
      <div class="normal-group">
        <span class="field-label">正常分组</span>
        <ZSelect v-model="normalSelection" multiple clearable class="normal-select" :options="normalOptions" :placeholder="editing ? '不使用' : '不使用（隐藏移回正常按钮）'" aria-label="正常分组" />
        <span class="help">可多选，移回时账户同时加入所选的全部分组。{{ editing ? '仅供此计划自动移回使用。' : '手动“移回正常”和日志触发的自动移回共用此设置。移组不改变账户调度状态。' }}</span>
      </div>
      <div v-if="editing" class="normal-group">
        <ZSwitch v-model="editing.autoRestore" label="未降智时自动移回正常分组" />
        <span class="help">仅在本计划明确判定未降智时执行。失败、不确定或分组已变化时保留原分组。</span>
      </div>
      <div v-if="params.autoDisable" class="notice tone-warning block"><TriangleAlert :size="15" />关闭账户调度后，定时计划会跳过该账户，无法自动复测恢复。</div>
      <div class="notice tone-warning block"><TriangleAlert :size="15" /><span>移组会用目标分组<b>替换</b>账户原有的全部分组。</span></div>
    </section>

    <section v-if="currentSection === 'passive'" ref="panel" class="panel passive" tabindex="-1" :aria-labelledby="id('passive')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><Activity :size="17" /></span><div>
          <h3 :id="id('passive')">被动检测</h3>
          <p>观察成功的业务请求。命中后排队主动检测，降智结论和账户处理以主动检测结果为准。</p>
        </div></div>
        <ZSwitch v-model="passive.enabled" label="启用被动检测" />
      </div>
      <div class="grid">
        <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="passive.plans" multiple clearable collapse-tags :options="planOptions" placeholder="全部订阅" aria-label="被动检测订阅筛选" /></div>
        <div class="field"><span class="field-label">分组</span><ZSelect v-model="passive.groups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="被动检测分组筛选" /></div>
        <p class="help span-all">每项可多选，留空不限。两项都设置时须同时符合。此范围独立于日志触发。</p>
      </div>
      <div class="plan-line">
        <strong>检测内容</strong>
        <ZButton size="small" :disabled="!cfg.keyId" :loading="loadingModels" @click="fetchModels">读取模型</ZButton>
        <ZButton size="small" :disabled="passive.rules.length >= 128" @click="addRule">添加模型</ZButton>
      </div>
      <datalist :id="id('passive-models')"><option v-for="m in models" :key="m" :value="m" /></datalist>
      <div class="passive-rules">
        <div v-for="(rule,i) in passive.rules" :key="i" class="passive-rule">
          <label class="field">
            <span class="field-label">上游模型</span>
            <input v-model.trim="rule.model" class="control" :list="id('passive-models')" :aria-label="'上游模型 '+(i+1)" placeholder="输入或选择模型" maxlength="128" required>
          </label>
          <div class="field">
            <span class="field-label">HTTP Safety Buffering</span>
            <ZSelect v-model="rule.safety" :options="safetyOptions" :aria-label="'HTTP Safety Buffering '+(i+1)" />
          </div>
          <label v-for="field in sampleFields" :key="field.key" class="field">
            <span class="field-label">{{ field.label }}</span>
            <input class="control" type="number" :aria-label="field.label+' '+(i+1)" :value="rule[field.key]" min="0" max="1" step="any" placeholder="忽略" @input="setSample(rule,field.key,$event)">
          </label>
          <ZButton size="small" variant="text" :aria-label="'删除模型规则 '+(i+1)" @click="passive.rules.splice(i,1)">删除</ZButton>
        </div>
      </div>
      <p v-if="passiveError" role="alert" class="help text-danger">{{ passiveError }}</p>
      <div class="rule-notes help">
        <p>只匹配上方模型。top_p 留空表示不单独触发，取值 0–1，误差小于 0.001。请求显式指定的 top_p 不参与匹配。</p>
        <p>自动模式优先看 Safety，关闭时触发，开启时跳过。有可信 HTTP 头但缺少 Safety 时触发，若 top_p 接近 1 且未命中设定值则跳过。无可信头时仅看 HTTP top_p。</p>
        <p>其他模式下，所选 Safety 条件或 HTTP top_p 任一命中即可触发。缺失仅在有可信 HTTP 头时生效。WebSocket 只看 WS top_p。</p>
      </div>
      <div class="notice tone-info block"><Info :size="15"/><span>请在 CPR 绑定「attempt」中间件和「请求完成」事件。主动检测使用全局计量 Key 和检测方法，与日志触发共用 {{ cfg.triggerCooldownMinutes }} 分钟冷却，检测前不移组。</span></div>
      <div class="plan-line">
        <strong>账户观测 · {{ observations.accounts.length }}</strong>
        <ZButton size="small" :loading="refreshing" @click="refreshPassive()"><template #icon><RefreshCw :size="14" /></template>刷新观测</ZButton>
      </div>
      <p v-if="errorTrigger?.passive && errorTrigger.error" class="help text-danger">{{ errorTrigger.error }}</p>
      <p v-if="observations.scopePending" class="help text-danger">暂时无法读取账户范围，已暂停本次观测，后台维护时重试。</p>
      <p v-if="observations.dropped" class="help text-danger">缓存已满，已跳过 {{ observations.dropped }} 条观测。</p>
      <ZInput v-if="observations.accounts.length" v-model="observedFilter" aria-label="筛选被动观测" placeholder="搜索账户、模型或请求 ID" />
      <p v-if="!observed.length" class="help">暂无匹配的有效观测。</p>
      <div v-else :key="observedFilter" class="observations" role="region" aria-label="账户观测列表" tabindex="0" @scroll="showMoreObservations">
        <details v-for="a in observed.slice(0,observedLimit)" :key="a.accountId" class="observation">
          <summary>
            <ChevronDown :size="14" />
            <strong>{{ accountNames.get(a.accountId) || a.accountId }}</strong>
            <span class="pill sm" :class="a.matched && a.inScope ? 'tone-warning':'tone-neutral'">{{ !a.inScope ? '范围外' : a.matched == null ? '旧观测' : a.matched ? '命中' : '未命中' }}</span>
            <span class="help observation-meta">{{ a.model }} · {{ a.signals.websocket ? 'WS' : 'HTTP' }} · {{ date(a.at) }}</span>
          </summary>
          <div class="observation-body">
            <span>{{ passiveReasons[a.reason] || a.reason }} · top_p = {{ a.signals.topP ?? '缺失' }}{{ a.signals.explicit?'（显式指定，已忽略）':'' }} · Safety Buffering = {{ a.signals.websocket?'忽略':a.signals.safety ?? '缺失' }}</span>
            <div class="plan-line"><span class="mono">{{ a.requestId }}</span>
              <template v-if="resetting===a.requestId">
                <ZButton size="small" :disabled="refreshing" @click="refreshPassive(a)">确认清除观测</ZButton>
                <ZButton size="small" @click="resetting=''">取消</ZButton>
              </template>
              <ZButton v-else size="small" @click="resetting=a.requestId">重置观测</ZButton>
            </div>
          </div>
        </details>
      </div>
      <details class="legacy-ws" :open="ws.enabled">
        <summary class="subhead">旧版 WebSocket 日志触发</summary>
        <div class="field">
          <ZSwitch v-model="ws.enabled" label="监测上游 WebSocket 的 top_p" />
          <span class="help">仅供已绑定旧版事件的实例使用，沿用「日志触发」的筛选、冷却与检测前移组设置。仅监测 OpenAI OAuth 账户。请在 CPR 实例的「事件观察」中启用「上游 WebSocket 事件」。上游 HTTP/SSE 请求不计入。命中后在下次后台维护时排队。</span>
          <div v-if="ws.enabled" class="grid ws-settings">
            <div class="field">
              <label class="field-label" :for="id('ws-model')">WS 监测模型</label>
              <input :id="id('ws-model')" v-model.trim="ws.model" class="control" required maxlength="128">
              <span class="help">精确匹配客户端请求的模型名，默认 gpt-6.3-astra。</span>
            </div>
            <div class="field">
              <label class="field-label" :for="id('ws-value')">触发 top_p</label>
              <input :id="id('ws-value')" v-model.number="ws.topP" class="control" type="number" required min="0" max="1" step="any">
              <span class="help">等于该值时命中。默认 0.98，范围 0–1。</span>
            </div>
            <div class="field">
              <label class="field-label" :for="id('ws-count')">连续命中次数</label>
              <input :id="id('ws-count')" v-model.number="ws.consecutive" class="control" type="number" required min="1" max="100" step="1">
              <span class="help">按账户累计，默认 2 次。设为 1 可单次触发。未命中或缺少数值时重新计数。</span>
            </div>
          </div>
        </div>
      </details>
    </section>

    <!-- 4. Request log trigger -->
    <section v-if="currentSection === 'trigger'" ref="panel" class="panel trigger" tabindex="-1" :aria-labelledby="id('trigger')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><BellRing :size="17" /></span><div><h3 :id="id('trigger')">请求日志触发</h3><p>错误码命中时按全局配置排队检测。以下筛选、冷却和移组设置也适用于「被动检测」中的旧版 WebSocket 日志触发。</p></div></div>
        <div v-if="triggerState" class="panel-actions"><span class="pill dot" :class="triggerState.tone">{{ triggerState.text }}</span></div>
      </div>
      <div class="grid">
        <div class="field">
          <label class="field-label" :for="id('codes')">触发错误码</label>
          <input :id="id('codes')" v-model="codesText" class="control" placeholder="例如 503, server_is_overloaded" :aria-describedby="id('codes-help')" :aria-invalid="invalidCodes.length > 0 || undefined">
          <span v-if="invalidCodes.length" :id="id('codes-help')" class="help text-danger field-error"><CircleAlert :size="12" aria-hidden="true" />无效错误码 · {{ invalidCodes.join('、') }}</span>
          <span v-else :id="id('codes-help')" class="help">可混填 100–599 的 HTTP 状态码和上游错误码，用逗号或空格分隔，最多 32 个。留空仅关闭错误码触发。</span>
        </div>
        <div class="field">
          <label class="field-label" :for="id('cooldown')">冷却时间（分钟）</label>
          <input :id="id('cooldown')" class="control" type="number" min="0" max="1440" step="1" :value="cfg.triggerCooldownMinutes" :aria-describedby="id('cooldown-help')" @input="number($event, 'triggerCooldownMinutes')">
          <span :id="id('cooldown-help')" class="help">与被动检测共用。默认 30，范围 0–1440，0 表示不冷却。</span>
        </div>
        <div v-if="errorTrigger" class="field">
          <span class="field-label">运行状态</span>
          <dl class="stats">
            <div v-if="errorTrigger.ws"><dt>最近 WS 响应</dt><dd class="tabular">{{ errorTrigger.wsObservedAt ? date(errorTrigger.wsObservedAt) : '等待匹配的响应' }}</dd></div>
            <div><dt>最近检查</dt><dd class="tabular">{{ date(errorTrigger.checkedAt) }}</dd></div>
            <div><dt>最近命中</dt><dd v-if="errorTrigger.matchedAt" :title="`${errorTrigger.matchedAccount || '未知账户'} · ${errorTrigger.matchedCode} · ${date(errorTrigger.matchedAt)}`">{{ errorTrigger.matchedAccount || '未知账户' }} · <b>{{ errorTrigger.matchedCode }}</b> · <span class="tabular">{{ date(errorTrigger.matchedAt) }}</span></dd><dd v-else class="muted">暂无</dd></div>
            <div><dt>累计触发</dt><dd class="tabular">{{ errorTrigger.matchedTotal }} 次</dd></div>
          </dl>
        </div>
        <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="cfg.triggerPlans" multiple clearable collapse-tags :options="planOptions" placeholder="全部订阅" aria-label="日志触发订阅筛选" /></div>
        <div class="field"><span class="field-label">分组</span><ZSelect v-model="cfg.triggerGroups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="日志触发分组筛选" /></div>
        <p class="help">每项可多选，留空表示不限。两项都设置时，账户须同时符合订阅类型和分组条件。</p>
      </div>
      <div class="field pending-group">
        <span class="field-label">检测前移入待测试分组</span>
        <ZSelect v-model="cfg.triggerPendingGroupId" class="normal-select" :options="pendingOptions" placeholder="不移组（默认）" aria-label="检测前移入待测试分组" />
        <span class="help">仅对通过上述筛选和冷却检查的日志触发任务生效。移组校验失败时停止本次检测，原因见检测历史。</span>
      </div>
      <template v-if="cfg.triggerPendingGroupId">
        <div class="normal-group">
          <ZSwitch v-model="cfg.triggerAutoRestore" label="未降智时自动移回正常分组" />
          <span class="help">仅在本次日志检测明确判定为“未降智”时移回。证据不足、检测失败或取消时保留在待测试组。</span>
        </div>
        <div v-if="cfg.triggerAutoRestore" class="normal-group">
          <span class="field-label">正常分组</span>
          <ZSelect v-model="normalSelection" multiple clearable class="normal-select" :options="normalOptions" placeholder="选择正常分组（可多选）" aria-label="正常分组" />
          <span class="help">与账户列表的“移回正常”共用，账户同时加入所选的全部分组。确认降智时按“降智处理”设置执行。</span>
          <span v-if="restoreError" class="help text-danger field-error" role="status"><CircleAlert :size="12" aria-hidden="true" />{{ restoreError }}</span>
        </div>
        <div class="notice tone-warning block"><TriangleAlert :size="15" /><span>待测试分组将<b>替换原有全部分组</b>。请确保普通用户的 Key 无权调用该组，计量 Key 可用于检测。移回时只加入所选的正常分组。</span></div>
      </template>
      <div v-if="errorTrigger?.error" class="notice tone-danger block"><CircleAlert :size="15" /><span>最近错误：{{ errorTrigger.error }}</span></div>
    </section>

    <!-- 6. Fingerprint bank -->
    <section v-if="currentSection === 'bank'" ref="panel" class="panel bank" tabindex="-1" :aria-labelledby="id('bank')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><Fingerprint :size="17" /></span><div><h3 :id="id('bank')">lm-detector 指纹库</h3><p>来源 <span class="mono source">https://lm.ikale.io/data/</span>（lm-detector 参考库与检测器）；下载经兼容性与离线评分校验后应用，进行中的检测继续使用原版本。</p></div></div>
        <div class="panel-actions"><ZButton :loading="pending==='bank:check'" :disabled="busy" @click="emit('bank', 'check')"><template #icon><RefreshCw :size="14" /></template>检查更新</ZButton></div>
      </div>
      <dl class="meta-grid">
        <div v-for="item in bankMeta" :key="item.label" class="meta-item"><dt>{{ item.label }}</dt><dd :class="{ mono: item.mono, tabular: !item.mono }" :title="item.value">{{ item.value }}</dd></div>
      </dl>
      <div class="plan-line help">
        <span>当前库 {{ storage(banks.active) }}</span>
        <span v-if="banks.previous">上一版本 {{ storage(banks.previous) }}</span>
      </div>
      <div v-if="banks.update.error" class="notice tone-danger block" role="alert"><CircleAlert :size="15" /><span>{{ banks.update.error }}</span></div>
      <div v-if="banks.update.available" class="update">
        <div class="update-text">
          <b>发现新指纹库 · <span class="mono">{{ banks.update.available.commit.slice(0, 12) }}</span></b>
          <span v-if="banks.update.available.storedBytes">预计存储 {{ storage(banks.update.available) }}</span>
          <span v-if="Math.max(banks.update.available.rawBytes || 0, banks.update.available.storedBytes || 0) > 0.9 * 16777216">原始数据或编码后体积已超过 16 MiB 上限的 90%，后续更新可能需要升级插件。</span>
          <span>新增：{{ banks.update.added.join('、') || '无' }}</span>
          <span>移除：{{ banks.update.removed.join('、') || '无' }}</span>
        </div>
        <ZButton type="primary" :loading="pending==='bank:apply'" :disabled="busy" @click="emit('bank', 'apply')"><template #icon><Download :size="14" /></template>下载并应用</ZButton>
      </div>
      <div class="bank-row">
        <div class="button-row">
          <ZButton :disabled="!banks.previous || busy" :loading="pending==='bank:rollback'" @click="emit('bank', 'rollback')"><template #icon><Undo2 :size="14" /></template>回退上一版本</ZButton>
          <ZButton :disabled="banks.active.hash === banks.builtin.hash || busy" :loading="pending==='bank:builtin'" @click="emit('bank', 'builtin')"><template #icon><ArchiveRestore :size="14" /></template>恢复内置库</ZButton>
        </div>
        <button type="button" class="link-toggle" :aria-expanded="showModels" @click="showModels = !showModels">{{ showModels ? '收起模型列表' : `查看当前全部模型（${banks.active.models.length}）` }}<ChevronDown :size="14" :class="{ flipped: showModels }" aria-hidden="true" /></button>
      </div>
      <div v-if="showModels" class="chips model-list"><span v-for="m in banks.active.models" :key="m.id" class="chip static" :title="m.id">{{ m.label }}</span></div>
      <div class="subhead">自动更新</div>
      <div class="grid">
        <div class="field">
          <span class="field-label">自动检查更新</span>
          <div class="switch-cell"><ZSwitch v-model="cfg.autoCheckUpdates" label="后台定期检查（手动应用）" /></div>
        </div>
        <div class="field"><label class="field-label" :for="id('updateIntervalHours')">检查间隔（小时）</label><input :id="id('updateIntervalHours')" class="control" type="number" min="1" max="720" :value="cfg.updateIntervalHours" @input="number($event, 'updateIntervalHours')"></div>
        <div class="field">
          <span class="field-label">HTTPS 镜像前缀（可选）</span>
          <ZInput v-model="cfg.mirrorPrefix" placeholder="https://your-mirror.example" aria-label="GitHub镜像前缀" :aria-describedby="id('mirror-help')" />
          <span :id="id('mirror-help')" class="help">留空时依次使用 lm.ikale.io 与 jsdmirror 镜像；填写后实际地址为 镜像前缀/https://lm.ikale.io/data/…，保存后生效。</span>
        </div>
      </div>
      <details class="plan-preview disclosure danger-zone">
        <summary>准备降级至 2.2.1</summary>
        <p>此操作会清空所有定时计划和在线指纹库，切回 2.2.1 内置库。保留首个主动检测方法，清除复检与被动检测配置。仅在降级插件前使用，请先导出配置。</p>
        <label class="confirm-check"><input type="checkbox" v-model="confirmDowngrade"> 我已备份，确认清理计划与在线库</label>
        <ZButton type="danger" variant="plain" :disabled="dirty || busy || !confirmDowngrade" :loading="pending==='downgrade'" @click="emit('downgrade')">清理并准备降级</ZButton>
      </details>
    </section>

    <!-- 7. Backup -->
    <section v-if="currentSection === 'backup'" ref="panel" class="panel backup" tabindex="-1" :aria-labelledby="id('backup')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><DatabaseBackup :size="17" /></span><div><h3 :id="id('backup')">配置备份</h3><p>导出已保存参数（不含 API 密钥或账号凭据），重装或迁移后导入；导入后需核对并保存才生效。</p></div></div>
        <div class="panel-actions">
          <input ref="configFile" type="file" accept=".json,application/json" aria-label="配置文件" hidden @change="importConfig">
          <ZButton :disabled="busy || importing" @click="exportConfig"><template #icon><Download :size="14" /></template>导出配置</ZButton>
          <ZButton :disabled="busy" :loading="importing" @click="configFile?.click()"><template #icon><Upload :size="14" /></template>导入配置</ZButton>
        </div>
      </div>
      <div v-if="fileNotice" class="notice tone-info block" role="status"><Info :size="15" /><span>{{ fileNotice }}</span></div>
      <div v-if="exportedJson" class="export">
        <div class="button-row">
          <ZButton :disabled="busy" @click="copyConfig"><template #icon><Copy :size="14" /></template>复制配置 JSON</ZButton>
          <ZButton variant="text" @click="exportedJson = ''">收起备份</ZButton>
        </div>
        <textarea ref="exportedField" class="control mono json" :value="exportedJson" readonly rows="8" aria-label="导出的配置JSON" spellcheck="false" />
      </div>
      <span v-else-if="!fileNotice" class="help">参数保存在宿主中，更新同一插件实例会自动沿用。</span>
    </section>
    </div>
  </form>
</template>

<style scoped>

.confirm-switch { margin-bottom: var(--space-5); }
/* ---------- Layout: save bar on top, source list on the left ---------- */
.settings {
  display: grid; grid-template-columns: 196px minmax(0, 1fr); gap: 16px 24px;
  align-items: start; min-width: 0; max-width: 1400px; margin: auto;
}

/* Save bar: control-layer material that follows the scroll under the toolbar. */
.savebar {
  grid-column: 1/-1; position: sticky; top: var(--sticky-top); z-index: 20;
  display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px 16px;
  padding: 12px 14px 12px 20px; border-radius: var(--radius-card);
  background: var(--material-raised); -webkit-backdrop-filter: var(--blur-material); backdrop-filter: var(--blur-material);
  box-shadow: var(--shadow-card);
  transition: box-shadow var(--dur-pop) var(--ease-out);
}
.savebar.floating { box-shadow: var(--shadow-raised); }
.savebar-text { flex: 1 1 260px; min-width: 0; }
.savebar h2 { font: var(--text-headline); color: var(--label); }
.savebar p { margin-top: 2px; font-size: var(--text-footnote); line-height: 1.5; }
.savebar-actions { display: flex; align-items: center; gap: 12px; margin-left: auto; }
.save-state { display: inline-flex; min-width: 7.5em; justify-content: flex-end; }
.saved { display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-footnote); color: var(--label-3); }
.saved svg { color: var(--green); }

/* Source list, in the manner of a settings window sidebar. */
.section-nav { position: sticky; top: calc(var(--sticky-top) + 88px); display: grid; gap: 2px; max-height: calc(100dvh - var(--sticky-top) - 104px); overflow: auto; padding: 2px; }
.section-nav button {
  display: flex; align-items: center; gap: 10px; min-height: 36px; padding: 6px 10px; border: none;
  background: transparent; border-radius: var(--radius-control); font-size: 14px; font-weight: 500;
  color: var(--label); cursor: pointer; white-space: nowrap; text-align: left;
  transition: background-color var(--dur-hover) var(--ease-out), color var(--dur-hover) var(--ease-out), transform var(--dur-press) var(--ease-out);
}
.section-nav .panel-icon { width: 24px; height: 24px; border-radius: 7px; box-shadow: inset 0 0 0 .5px rgb(0 0 0 / 10%); }
.section-nav button:hover { background: var(--fill-1); }
.section-nav button:active { background: var(--fill-2); transform: scale(var(--press-scale)); }
.section-nav button[aria-current] { background: var(--accent); color: var(--on-accent); font-weight: 600; }
.section-nav button[aria-current] .panel-icon { box-shadow: 0 0 0 1.5px rgb(255 255 255 / 75%); }
.section-nav button:focus-visible { outline-offset: 0; }
.section-list { min-width: 0; }
.section-list .panel { scroll-margin-top: calc(var(--sticky-top) + 96px); animation: panel-in var(--dur-spring) var(--spring-smooth); }
.section-list .panel:focus { outline: none; }
.section-list .panel:focus-visible { outline: 3px solid var(--focus-ring); outline-offset: 2px; }
@keyframes panel-in { from { opacity: 0; transform: translateY(var(--shift-sm)); } }

/* Squircle icons give each section its own colour, as in a settings window. */
.request { --icon-color: #0a7cf0; }
.rules { --icon-color: #8e5bd8; }
.actions { --icon-color: #e5484d; }
.passive { --icon-color: #087f8c; }
.passive > .plan-line { margin: 20px 0 12px; }
.legacy-ws summary { cursor:pointer; }
@media(min-width:600px) { .passive > .grid { grid-template-columns:repeat(2,minmax(0,1fr)); } }
.passive-rules { container-type: inline-size; }
.passive-rule { display:grid; grid-template-columns:minmax(0,1.45fr) minmax(0,1.25fr) repeat(2,minmax(0,.78fr)) auto; gap:8px; align-items:end; padding:5px 0; }
.passive-rule > button { align-self:end; margin-bottom:3px; }
.passive-rule:not(:first-child) .field-label { display:none; }
.passive-rule .field { min-width:0; }
.passive-rule .field-label { font-size:12px; }
@container (max-width: 670px) {
  .passive-rule { grid-template-columns:repeat(2,minmax(0,1fr)) auto; gap:8px; padding:10px 0; border-bottom:1px solid var(--separator); }
  .passive-rule .field:nth-child(2) { grid-column:2 / -1; }
  .passive-rule:not(:first-child) .field-label { display:block; }
}
.rule-notes { display:grid; gap:3px; margin-top:10px; }
.observations { margin-top:8px; max-height:min(300px,40dvh); overflow-y:auto; border:1px solid var(--separator); border-radius:var(--radius-control); }
.observation + .observation { border-top:1px solid var(--separator); }
.observation summary { display:flex; align-items:center; gap:8px; padding:9px 10px; font-size:13px; cursor:pointer; list-style:none; }
.observation summary::-webkit-details-marker { display:none; }
.observation summary:hover, .observation[open] { background:var(--surface-fill); }
.observation summary strong { flex:1; min-width:0; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
.observation summary svg { transform:rotate(-90deg); color:var(--label-3); }
.observation[open] summary svg { transform:none; }
.observation-meta { max-width:55%; overflow-wrap:anywhere; }
.observation-body { padding:0 12px 10px 32px; display:grid; gap:4px; font-size:12px; line-height:1.6; overflow-wrap:anywhere; }
.observation-body .mono { flex:auto; }
@media(max-width:760px) {
  .observation summary { flex-wrap:wrap; row-gap:3px; }
  .observation-meta { flex-basis:100%; max-width:none; padding-left:22px; }
}
.trigger { --icon-color: #f08a12; }
.schedule { --icon-color: #1f9d6d; }
.bank { --icon-color: #5b63d3; }
.backup { --icon-color: #7c8692; }
.panel-icon { background: var(--icon-color); color: white; border-radius: 8px; }

@media(max-width: 1050px) {
  .settings { grid-template-columns: minmax(0,1fr); gap: 12px; }
  .section-nav { position: static; display: flex; flex-wrap: wrap; gap: 4px; max-height: none; overflow: visible; }
  .section-nav button { padding: 6px 12px 6px 8px; gap: 8px; font-size: 13px; background: var(--surface); box-shadow: var(--shadow-card); }
  .section-nav button:hover { background: color-mix(in srgb, var(--label) 4%, var(--surface)); }
}
@media(max-width: 600px) {
  .section-nav { display: grid; grid-template-columns: repeat(4, minmax(0,1fr)); }
  .section-nav button { flex-direction: column; justify-content: center; gap: 4px; padding: 8px 0; font-size: 12px; text-align: center; }
  .section-list .panel { scroll-margin-top: 120px; }
}

/* ---------- Schedule plans ---------- */
.plan-card, .plan-empty { border-radius: var(--radius-card); margin: 16px 0; padding: 16px 18px; display: grid; gap: 10px; font-size: 13px; }
.plan-card { box-shadow: inset 0 0 0 1px var(--separator); transition: box-shadow var(--dur-hover) var(--ease-out); }
.plan-card:hover { box-shadow: inset 0 0 0 1px var(--separator-strong); }
.plan-card:has(:focus-visible) { box-shadow: inset 0 0 0 1px var(--separator-strong); }
.plan-empty { justify-items: center; gap: 6px; padding: 40px 16px; background: var(--surface-fill); text-align: center; color: var(--label-3); }
.plan-empty strong { font: var(--text-headline); color: var(--label); }
.plan-toolbar { margin-bottom: 12px; display: grid; gap: 14px; }
.plan-line { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; overflow-wrap: anywhere; }
.plan-line strong { font-size: 15px; font-weight: 600; flex: auto; }
.plan-preview { margin: 18px 0; padding: 12px 14px; border-radius: var(--radius-md); background: var(--surface-fill); font-size: 13px; line-height: 1.9; overflow: auto; max-height: 260px; overflow-wrap: anywhere; }
.plan-preview summary { font-weight: 600; color: var(--label); }
.plan-preview summary:hover { color: var(--accent-text); }
.plan-preview p { margin-top: 8px; line-height: 1.6; }
.confirm-check { display: flex; align-items: center; gap: 8px; margin: 10px 0; cursor: pointer; }
.confirm-check input { width: 16px; height: 16px; margin: 0; accent-color: var(--red); }
.danger-zone { box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--red) 25%, transparent); background: color-mix(in srgb, var(--red) 4%, var(--surface)); }
/* Plan sub-sections: a segmented control. */
.plan-tabs { display: inline-flex; flex-wrap: wrap; gap: 2px; justify-self: start; max-width: 100%; padding: 2px; border-radius: 9px; background: var(--fill-2); }
.plan-tab {
  min-height: 28px; padding: 0 14px; border: 0; border-radius: 7px; background: transparent; color: var(--label-2);
  font-size: 13px; font-weight: 500; cursor: pointer;
  transition: background-color var(--dur-hover) var(--ease-out), color var(--dur-hover) var(--ease-out), box-shadow var(--dur-hover) var(--ease-out);
}
.plan-tab:hover { color: var(--label); }
.plan-tab[aria-pressed=true] { background: var(--surface); color: var(--label); font-weight: 600; box-shadow: var(--shadow-control); }

/* ---------- Fields ---------- */
.pending-group { margin-top: 20px; border-top: 1px solid var(--separator); padding-top: 20px; }
.pending-group .normal-select { max-width: 420px; }
.grid { display: grid; grid-template-columns: minmax(0, 1fr); gap: 18px 20px; }
.span-all { grid-column: 1 / -1; }
.field-row { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; }
.inline-control { display: flex; gap: 8px; min-width: 0; }
.inline-control > :first-child { flex: 1; min-width: 0; }
.help-icon { display: inline-block; margin-left: 4px; vertical-align: -2px; }
.help.detail { cursor: help; }
.field-error { display: inline-flex; align-items: center; gap: 4px; animation: field-nudge .3s var(--ease-out) 1; }
.subhead {
  margin: 24px 0 14px; padding-top: 20px; border-top: 1px solid var(--separator);
  font-size: 13px; font-weight: 600; color: var(--label);
}
.notice.block { margin-top: 16px; }
.notice.block:first-child, .panel-head + .notice.block { margin-top: 0; margin-bottom: 16px; }
.button-row { display: flex; flex-wrap: wrap; gap: 8px; }

/* Native inputs share the library text-field look: hairline, accent focus ring. */
.control {
  width: 100%; min-width: 0; height: var(--z-control-height); padding: 0 12px;
  border: 0; border-radius: var(--radius-control); outline: 0;
  background: var(--z-input-bg); color: var(--label);
  box-shadow: var(--z-input-shadow);
  font-size: var(--z-font-size); font-weight: 500;
  transition: box-shadow var(--dur-hover) var(--ease-out), background-color var(--dur-hover) var(--ease-out);
}
.control:hover:not(:focus) { box-shadow: var(--z-input-hover-shadow); }
.control:focus { box-shadow: var(--z-input-active-shadow); }
.control[aria-invalid=true] { box-shadow: inset 0 0 0 1px var(--red); }
.control[aria-invalid=true]:focus { box-shadow: var(--z-input-error-active-shadow); }
.control:disabled, .control[readonly] { background: var(--surface-fill); }
.control::placeholder { font-weight: 400; color: var(--label-3); opacity: .85; }
.control[type=number] { appearance: textfield; -moz-appearance: textfield; font-variant-numeric: tabular-nums; }
.control[type=number]::-webkit-inner-spin-button, .control[type=number]::-webkit-outer-spin-button { margin: 0; appearance: none; -webkit-appearance: none; }
textarea.control { height: auto; padding: 9px 12px; line-height: 1.6; resize: vertical; font-weight: 400; }
textarea.control.mono { font-size: 12px; }
html[data-theme='dark'] .control { color-scheme: dark; }
.switch-cell { display: flex; align-items: center; min-height: var(--z-control-height); }

/* ---------- Degraded-model chips (toggle buttons) ---------- */
.models { margin-bottom: 20px; padding: 14px 16px 16px; border-radius: var(--radius-md); background: var(--surface-fill); display: grid; gap: 12px; }
.models-head { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 10px; }
.models-head .help { flex: 1 1 200px; }
.family { display: grid; grid-template-columns: 76px minmax(0, 1fr); gap: 6px 12px; align-items: start; }
.family-name { font-size: var(--text-footnote); font-weight: 600; line-height: 30px; color: var(--label-3); }
.chips { display: flex; flex-wrap: wrap; gap: 6px; }
.chip {
  display: inline-flex; align-items: center; gap: 7px; height: 30px; padding: 0 12px 0 8px;
  border-radius: var(--radius-pill); background: var(--surface); color: var(--label-2);
  box-shadow: inset 0 0 0 1px var(--separator-strong);
  font-size: var(--text-footnote); font-weight: 500; line-height: 1; white-space: nowrap;
  cursor: pointer; user-select: none;
  transition: background-color var(--dur-hover) var(--ease-out), box-shadow var(--dur-hover) var(--ease-out), color var(--dur-hover) var(--ease-out), transform var(--dur-press) var(--ease-out);
}
.chip:hover { box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--label) 32%, transparent); color: var(--label); }
.chip:active { transform: scale(var(--press-scale)); }
.chip.on { background: var(--accent-tint); color: var(--accent-text); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent); font-weight: 600; }
.chip.missing { box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--orange) 60%, transparent); color: var(--orange-text); background: var(--orange-tint); }
.chip:has(input:focus-visible) { outline: 3px solid var(--focus-ring); outline-offset: 1px; }
.chip.static { padding: 0 11px; cursor: default; }
.chip.static:hover { box-shadow: inset 0 0 0 1px var(--separator-strong); color: var(--label-2); }
.chip.static:active { transform: none; }
.tick {
  display: grid; place-items: center; width: 16px; height: 16px; flex: none; border-radius: 50%;
  box-shadow: inset 0 0 0 1.5px var(--separator-strong); color: var(--on-accent);
  transition: background-color var(--dur-hover) var(--ease-out), box-shadow var(--dur-hover) var(--ease-out);
}
.tick svg { animation: tick-in var(--dur-spring) var(--spring-snappy); }
@keyframes tick-in { from { opacity: 0; transform: scale(calc(var(--pop-scale) - .27)); } }
.chip.on .tick { background: var(--accent); box-shadow: none; }
.chip.missing .tick { box-shadow: inset 0 0 0 1.5px currentColor; }
.chip.missing.on .tick { background: currentColor; }
.chip.missing.on .tick svg { color: var(--surface); }
.visually-hidden { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; border: 0; }

/* ---------- Action options: grouped rows ---------- */
.options { display: grid; overflow: hidden; border-radius: var(--radius-md); box-shadow: inset 0 0 0 1px var(--separator); }
.option {
  display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px 24px;
  min-width: 0; padding: 14px 16px; transition: background-color var(--dur-hover) var(--ease-out);
}
.option + .option { border-top: 1px solid var(--separator); }
.option.on { background: var(--accent-tint); }
.option-main { display: flex; flex-direction: column; gap: 6px; min-width: 0; flex: 1 1 280px; }
.option-main :deep(label) { flex-direction: row-reverse; justify-content: space-between; min-height: 32px; }
.option-main :deep(label > span:last-child) { white-space: normal; line-height: 1.5; }
.normal-group { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; margin-top: 14px; }
.normal-group .field-label { white-space: nowrap; font-size: 13px; }
.normal-group .normal-select { flex: 0 1 340px; min-width: 200px; }
.normal-group .help { flex-basis: 100%; }
.rule-field { margin-bottom: 16px; }
.detection-method-field { gap: 8px; margin-bottom: 20px; }
.method-toggle {
  display: inline-grid; grid-template-columns: repeat(3, 1fr); align-self: start; width: min(100%, 360px);
  gap: 2px; padding: 2px; border-radius: 9px; box-shadow: inset 0 0 0 1px #dc4046;
  color: var(--red-text);
}
.method-toggle button {
  display: flex; justify-content: center; align-items: center; gap: 7px;
  min-height: 32px; padding: 0 6px; border: 0; border-radius: 7px;
  background: transparent; color: inherit; font: inherit; font-weight: 600; cursor: pointer;
  /* Selection colour switches at once; only the press scale animates. */
  transition: transform var(--dur-press) var(--ease-out);
}
.method-toggle button:hover { background: color-mix(in srgb, #dc4046 10%, transparent); }
.method-toggle button:active { transform: scale(var(--press-scale)); }
.method-toggle button[aria-pressed="true"] { background: #c42934; color: white; }
.method-toggle button:disabled { cursor: default; }
.method-toggle button:focus-visible { outline: 3px solid color-mix(in srgb, #dc4046 55%, transparent); outline-offset: 1px; }
.method-order { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; width: min(100%, 360px); }
.method-order li { display: grid; grid-template-columns: 1fr auto auto; align-items: center; gap: 6px; }

/* ---------- Trigger status ---------- */
.stats { display: grid; gap: 6px; padding: 10px 14px; border-radius: var(--radius-md); background: var(--surface-fill); font-size: var(--text-footnote); }
.stats > div { display: grid; grid-template-columns: 64px minmax(0, 1fr); gap: 10px; align-items: baseline; }
.stats dt { color: var(--label-3); }
.stats dd { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--label); }

/* ---------- Fingerprint bank ---------- */
.source { user-select: all; overflow-wrap: anywhere; }
.meta-grid {
  display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 1px; overflow: hidden;
  border-radius: var(--radius-md); background: var(--separator); box-shadow: 0 0 0 1px var(--separator);
}
.meta-item { display: flex; flex-direction: column; gap: 3px; min-width: 0; padding: 10px 14px; background: var(--surface); }
.meta-item dt { font-size: var(--text-footnote); color: var(--label-3); }
.meta-item dd { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; color: var(--label); }
.meta-item dd.mono { font-size: 12px; user-select: all; }
.update {
  display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 12px 16px;
  margin-top: 16px; padding: 12px 16px; border-radius: var(--radius-md);
  background: var(--accent-tint); color: var(--accent-text);
  animation: panel-in var(--dur-spring) var(--spring-smooth);
}
.update-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; font-size: var(--text-footnote); line-height: 1.6; overflow-wrap: anywhere; }
.update-text b { font-size: 13px; font-weight: 600; }
.bank-row { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px 20px; margin-top: 16px; }
.link-toggle {
  display: inline-flex; align-items: center; gap: 4px; padding: 4px 2px; border: 0; border-radius: var(--radius-sm); background: none; cursor: pointer;
  font-size: var(--text-footnote); font-weight: 500; color: var(--accent-text);
}
.link-toggle:hover { text-decoration: underline; text-underline-offset: 3px; }
.link-toggle svg { transition: transform var(--dur-spring) var(--spring-snappy); }
.link-toggle .flipped { transform: rotate(180deg); }
.model-list { margin-top: 12px; padding: 12px; border-radius: var(--radius-md); background: var(--surface-fill); animation: panel-in var(--dur-pop) var(--ease-out); }

/* ---------- Backup ---------- */
.export { display: grid; gap: 10px; margin-top: 16px; animation: panel-in var(--dur-spring) var(--spring-smooth); }
.json { min-height: 160px; }

@media (prefers-reduced-motion: reduce) { .tick svg { animation: none; } }
@media (min-width: 900px) { .grid.ws-settings { grid-template-columns: 1.4fr 1fr 1fr; } }
@media (min-width: 600px) { .grid { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
@media (min-width: 1200px) { .grid, .meta-grid { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
@media (max-width: 599px) {
  .savebar { padding: 10px 12px 10px 14px; border-radius: var(--radius-md); }
  .savebar p { display: none; }
  .savebar-text { flex-basis: auto; }
  .savebar-actions { gap: 8px; }
  .save-state { min-width: 0; }
  .family { grid-template-columns: minmax(0, 1fr); }
  .family-name { line-height: 1.5; }
  .models { padding: 12px; }
}
</style>
