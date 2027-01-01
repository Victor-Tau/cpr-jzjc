<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZInput } from '@codex-proxy/ui/input'
import { ZSelect } from '@codex-proxy/ui/select'
import { ZSegmented } from '@codex-proxy/ui/segmented'
import { ZSwitch } from '@codex-proxy/ui/switch'
import {
  Activity, ArchiveRestore, ArrowDown, ArrowUp, BellRing, CalendarClock, Check, ChevronDown, ChevronLeft, CircleAlert, Clock, Copy, DatabaseBackup, Download, Fingerprint, FolderOpen,
  Info, MousePointerClick, RefreshCw, RotateCcw, Save, ShieldAlert, SlidersHorizontal, TriangleAlert, Undo2, Upload, UserX,
} from '@lucide/vue'
import PassiveHelp from './PassiveHelp.vue'
import { createRequestId } from '../request-id'
import { emptySchedule, matchesSchedule, normalizeSchedules, period, useNormalGroupList } from '../schedules'
import { api, date, statusLabels } from '../api'
import { detectionMethodLabels, detectionMethodsOf, detectionModel } from '../types'
import type { PassiveRule, Account, Bank, Banks, Config, DetectionMethod, SchedulePlan, ScheduleStates, ErrorTrigger, Group, TriggerCode } from '../types'

const props = defineProps<{ config: Config; scheduleStates: ScheduleStates; revision: number; banks: Banks; keys: { id: string; name: string }[]; accounts: Account[]; accountsReady: boolean; groups: Group[]; selected: string[]; nextDue: number | null; scheduleError: string | null; busy: boolean; errorTrigger?: ErrorTrigger; pending?: string }>()
const emit = defineEmits<{ save: [config: Config]; run:[id:string]; downgrade:[]; bank: [operation: 'check' | 'apply' | 'rollback' | 'builtin']; error: [message: string] }>()

const uid = useId()
const id = (name: string) => `${uid}-${name}`

const sectionGroups = [
  { label: '检测进程', items: [
    { key: 'request', label: '检测请求', icon: SlidersHorizontal },
    { key: 'rules', label: '降智检测', icon: ShieldAlert },
    { key: 'actions', label: '降智处理', icon: UserX },
  ] },
  { label: '触发方式', items: [
    { key: 'manual', label: '手动触发', icon: MousePointerClick },
    { key: 'passive', label: '被动检测', icon: Activity },
    { key: 'trigger', label: '日志触发', icon: BellRing },
    { key: 'schedule', label: '定时检测', icon: CalendarClock },
  ] },
  { label: '插件管理', items: [
    { key: 'bank', label: '指纹库', icon: Fingerprint },
    { key: 'backup', label: '配置备份', icon: DatabaseBackup },
  ] },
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

const fingerprintOpen = defineModel<boolean>('fingerprintOpen', { required: true })
const generalOpen = defineModel<boolean>('generalOpen', { required: true })
async function showFingerprintModel(field = 'model') {
  fingerprintOpen.value = true
  await showSection('rules')
  const input = document.getElementById(id(field))
  input?.focus({ preventScroll: true })
  input?.scrollIntoView({ block: 'center', behavior: 'instant' })
}

function normalizeFilters(config: Config) {
  config.passive ??= {enabled:false, plans:[], groups:[], rules:['gpt-6.3-astra','gpt-6.2-astra','gpt-6.2-sol','gpt-6.1-sol'].map(model => {
    const target = model.endsWith('-astra') ? 0.98 : null
    return {model,safety:'auto',httpTopP:target,wsTopP:target}
  })}
  config.detectionMethod ??= 'fingerprint'
  config.triggerPlans ??= []
  config.triggerGroups ??= []
  config.skipDetectConfirm ??= false
  config.pendingGroupId ??= ''
  config.moveBeforeDetection ??= false
  config.autoRestore ??= false
  config.restoreOriginal ??= false
  config.manualRestoreOriginal ??= false
  normalizeSchedules(config)
  useNormalGroupList(config)
}
const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value))
const aliasText = (config: Config) => Object.entries(config.aliases).map(([a, b]) => `${a}=${b}`).join('\n')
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
const safetyOptions = [
  {value:'auto',label:'自动（推荐）'},
  {value:'disabled',label:'关闭时复测'},
  {value:'missing',label:'缺少标记时复测'},
  {value:'disabled_or_missing',label:'关闭或缺少时复测'},
  {value:'off',label:'不检查'},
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
const confirmBeforeDetect = computed({ get: () => !cfg.value.skipDetectConfirm, set: on => { cfg.value.skipDetectConfirm = !on } })
const editingId = ref<string|null>(null)
const editing = computed(() => cfg.value.schedules?.find(p => p.id === editingId.value))
const methodOptions = (Object.keys(detectionMethodLabels) as DetectionMethod[]).map(value => ({value, label: detectionMethodLabels[value]}))
const confirmationOptions = [{value: '', label: '不要求额外复检'}, ...methodOptions]
const selectedMethods = computed(() => detectionMethodsOf(cfg.value))
const methodHelp: Record<DetectionMethod, string> = {
  fingerprint: '发送数字挑战，按指纹库匹配结果判定。可在下方单独指定模型。',
  audio: '发送 10 ms 的 demo.wav。完整回复 NONE 或明确拒绝音频计为命中，AUDIO 或 audio_too_short 计为未命中。',
  top_p: '发送文本请求，不指定 top_p。上游返回 0.98 计为命中，1.0 计为未命中，其他值或缺失时证据不足。',
}
const confirmationMethod = computed({
  get: () => cfg.value.confirmationMethod ?? '',
  set: (value: DetectionMethod | '') => { cfg.value.confirmationMethod = value || undefined },
})
function setMethods(methods: DetectionMethod[]) {
  cfg.value.detectionMethod = methods[0]
  cfg.value.detectionMethods = methods.length > 1 ? methods : undefined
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
const pendingDelete = ref('')
const confirmDowngrade = ref(false)
function editPlan(p:SchedulePlan) {
  editingId.value=p.id
  pendingDelete.value=''
}
function newPlan(from?:SchedulePlan) {
  const list=cfg.value.schedules ??= []
  const plan:SchedulePlan=from ? clone(from) : {
    id:'',name:`定时计划 ${list.length+1}`,priority:0,
    schedule:emptySchedule()
  }
  plan.id=createRequestId()
  if (from) plan.name=from.name.slice(0,59)+' 副本'
  else {
    plan.schedule.timezone=Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  }
  plan.schedule.enabled=false
  list.push(plan)
  editPlan(plan)
}
function removePlan(id:string) {
  cfg.value.schedules=cfg.value.schedules?.filter(p=>p.id!==id)
  pendingDelete.value=''
}
const scopeLabel = (p:SchedulePlan) => p.schedule.scope==='ids' ? '固定账户' :
  p.schedule.filter.groups.map(id=>groupOptions.value.find(g=>g.value===id)?.label ?? id).join('、') || '全部分组'
const preview = computed(() => props.accounts.filter(a=>editing.value && matchesSchedule(a,editing.value.schedule)))
const storage = (bank:Bank) => {
  if (!bank.storedBytes) return bank.chunks ? '旧版存储' : '内置库 · 不占用在线存储'
  const capacity=props.banks.capacityBytes || 16777216
  return `${(bank.storedBytes/1048576).toFixed(2)} / ${capacity/1048576} MiB · ${(bank.storedBytes*100/capacity).toFixed(1)}%`
}
const codesText = ref(cfg.value.triggerErrorCodes.join(', '))
const models = ref<string[]>([])
const loadingModels = ref(false)
watch(() => cfg.value.keyId, () => { models.value = [] })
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
  c.normalGroupIds!.sort()
  return stable(c)
}
const savedSnapshot = computed(() => snapshot(props.config, props.config.aliases))
const dirty = computed(() => {
  const mapping = parseAliases(aliases.value)
  return !mapping || snapshot(cfg.value, mapping) !== savedSnapshot.value
})

type NumberKey = 'challengesPerRound' | 'maxOutputTokens' | 'timeoutSeconds' | 'maxConcurrency' | 'lowConfidencePercent' | 'degradedPercent' | 'confirmationRounds' | 'lowConfidenceRetries' | 'failureRetries' | 'retryDelaySeconds' | 'retentionPerAccount' | 'triggerCooldownMinutes' | 'updateIntervalHours'
interface NumberField { key: NumberKey; label: string; min: number; max?: number; step?: number; help: string; detail?: string }
function number(event:Event,key:NumberKey) {
  cfg.value[key]=Number((event.target as HTMLInputElement).value)
}
const fingerprintNumbers: NumberField[] = [
  { key: 'challengesPerRound', label: '每轮挑战数', min: 1, max: 3, step: 1, help: '默认 1。设为 3 时每轮 3 个回答，才有 lm-detector 校准置信度；1–2 只给排名。',
    detail: 'lm-detector 只为每轮 3 个有效回答校准置信度。挑战数小于 3 时，只按最高候选是否在降级名单内并连续确认轮数判定，概率阈值与低置信度复测不生效。挑战数为 3 时每轮请求量与 Key 用量约为 3 倍；失败重试按单个挑战计。' },
  { key: 'maxOutputTokens', label: '输出 token 上限', min: 512, max: 16384, help: '范围 512–16384。' },
  { key: 'lowConfidencePercent', label: '低置信度复测阈值（%）', min: 0, max: 100, step: 0.1, help: '最高候选概率低于此值时自动复测。' },
  { key: 'degradedPercent', label: '降智判定阈值（%）', min: 0, max: 100, step: 0.1, help: '符合判定规则且概率达到此值时计为命中。' },
  { key: 'lowConfidenceRetries', label: '低置信度额外复测次数', min: 0, max: 5, help: '低置信度时最多追加的复测次数（0–5）。' },
]
const requestNumbers: NumberField[] = [
  { key: 'timeoutSeconds', label: '单次请求超时（秒）', min: 0, step: 1, help: '默认 120 秒，0 表示仅受宿主调用预算限制。',
    detail: '执行时会提前预留校验和保存时间；页面即时执行预算为 170 秒，后台维护预算为 180 秒，默认 120 秒请求可完整等待，更长请求仍受本次剩余预算约束。预算内收到的部分正文通过样本校验后可接纳；仅推理内容不能作为样本。' },
  { key: 'triggerCooldownMinutes', label: '检测冷却时间（分钟）', min: 0, max: 1440, step: 1, help: '被动检测与日志触发按账户共用，手动和定时不受限制。默认 30，设为 0 关闭冷却。' },
  { key: 'maxConcurrency', label: '并行检测数（批内同时探测账户数）', min: 1, max: 16, step: 1, help: '默认 4，最多 16；过大可能触发计量 Key 限流。',
    detail: '同一后台回调内最多并行检测的账户数，可提升批量检测整体速度；宿主限制单次回调最多 16 路并发流，过大也可能触发计量 Key 限流而浪费重试。' },
]
const ruleNumbers: NumberField[] = [
  { key: 'confirmationRounds', label: '连续确认轮数', min: 1, max: 5, help: '每种方法独立计算连续命中轮数（1–5）。' },
  { key: 'failureRetries', label: '失败后重试（次）', min: 0, max: 99, step: 1, help: '每轮采样失败后额外重试 0–99 次，默认 4；0 表示只请求一次。计量 Key 明确无权访问、策略拒绝或额度耗尽时直接结束。' },
  { key: 'retentionPerAccount', label: '每账号保留检测记录数', min: 1, max: 100, help: '每个账户保留最近 1–100 条。检测期间调低上限后，下次提交或后台维护时清理旧记录。' },
  { key: 'retryDelaySeconds', label: '复测与失败重试间隔（秒）', min: 0, max: 3600, help: '最短间隔为 0–3600 秒。设为 0 时，时间预算充足即可连续执行。' },
]

const keyOptions = computed(() => props.keys.map(k => ({ value: k.id, label: k.name })))
const modelOptions = computed(() => models.value.map(m => ({ value: m, label: m })))
const effortOptions = ['', 'none', 'minimal', 'low', 'medium', 'high', 'xhigh'].map(s => ({ value: s, label: s || '不传递' }))
const groupChoices = computed(() => props.groups.map(g => ({ value: g.id, label: g.name })))
const pendingOptions = computed(() => [{ value: '', label: '未选择' }, ...groupChoices.value])
const targetOptions = computed(() => [{ value: '', label: '不使用（隐藏移入降智按钮）' }, ...groupChoices.value])
const normalSelection = computed({
  get: () => cfg.value.normalGroupIds ?? [],
  set: (ids: string[]) => { cfg.value.normalGroupIds = ids },
})
// A selected group that was deleted in the host still needs a tag so it can be removed.
const normalOptions = computed(() => [...groupChoices.value, ...normalSelection.value
  .filter(id => !props.groups.some(g => g.id === id))
  .map(id => ({ value: id, label: `已删除的分组 ${id}` }))])
const ruleOptions = [{ value: 'degraded_model', label: '出现降级模型' }, { value: 'target_mismatch', label: '与目标模型不匹配' }]
const targetModel = computed(() => {
  const model = cfg.value.requestModel.trim()
  return parseAliases(aliases.value)?.[model] || model
})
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
  const missing = cfg.value.degradedModels.filter(m => !known.has(m))
  return [
    ...[...families].map(([family, list]) => ({ family, name: familyNames[family] || family, models: list, missing: false })),
    ...(missing.length ? [{ family: '__missing__', name: '不在当前库', models: missing.map(m => ({ value: m, label: m })), missing: true }] : []),
  ]
})
const toggleModel = (model: string, checked: boolean) => {
  cfg.value.degradedModels = checked ? [...cfg.value.degradedModels, model] : cfg.value.degradedModels.filter(x => x !== model)
}

watch(() => cfg.value.moveBeforeDetection, enabled => {
  if (!enabled) cfg.value.autoRestore = false
})
const restoreOptions = [{ value: 'normal', label: '移回正常分组' }, { value: 'original', label: '移回原分组' }]
function restoreTarget(field: 'restoreOriginal' | 'manualRestoreOriginal') {
  return computed({
    get: () => cfg.value[field] ? 'original' : 'normal',
    set: (value: string) => { cfg.value[field] = value === 'original' },
  })
}
const autoTarget = restoreTarget('restoreOriginal')
const manualTarget = restoreTarget('manualRestoreOriginal')
const restoreError = computed(() => {
  const c = cfg.value
  if (!c.moveBeforeDetection) return ''
  if (!c.pendingGroupId) return '请选择待测试分组'
  if (!c.autoRestore || c.restoreOriginal) return ''
  const normal = c.normalGroupIds ?? []
  if (!normal.length) return '请选择未降智后移回的正常分组'
  if (normal.some(g => [c.pendingGroupId, c.targetGroupId].includes(g))) return '正常分组须与待测试、降智目标分组不同'
  return ''
})
const invalidCodes = computed(() => splitCodes(codesText.value).filter(code => /^\d+$/.test(code)
  ? Number(code) < 100 || Number(code) > 599
  : !/^[a-zA-Z][a-zA-Z0-9_.-]{0,95}$/.test(code)))
const triggerState = computed(() => {
  const t = props.errorTrigger
  if (!t) return null
  const labels = t.codes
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
  Object.assign(cfg.value, { lowConfidencePercent: 20, degradedPercent: 90, confirmationRounds: 1, lowConfidenceRetries: 1, failureRetries: 4, requestRejectedAction: 'continue', retryDelaySeconds: 10, retentionDays: 3, retentionPerAccount: 10 })
  codesText.value = 'server_is_overloaded'
  rulesNotice.value = '已填入默认规则，失败重试 4 次、请求拒绝后保留调度、监听过载错误码。保存后生效。'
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
  const key = cfg.value.keyId
  try {
    const result = await api.models(key)
    if (key === cfg.value.keyId) models.value = result.models
  } catch (e) {
    if (key === cfg.value.keyId) emit('error', (e as Error).message)
  } finally { loadingModels.value = false }
}
function save() {
  if (passiveError.value) {
    showSection('passive')
    emit('error',passiveError.value)
    return
  }
  if (restoreError.value) { showSection('actions'); emit('error', restoreError.value); return }
  if (invalidCodes.value.length) { showSection('trigger'); emit('error', `无效触发错误码 · ${invalidCodes.value.join('、')}`); return }
  cfg.value.requestModel = cfg.value.requestModel.trim()
  if (!cfg.value.requestModel || new TextEncoder().encode(cfg.value.requestModel).length > 128) {
    showFingerprintModel()
    emit('error', '请填写指纹检测模型，最长 128 字节。')
    return
  }
  const mapping = parseAliases(aliases.value)
  if (!mapping) { showFingerprintModel('aliases'); emit('error', '模型别名每行须为 请求名称=指纹库模型ID'); return }
  cfg.value.aliases = mapping
  cfg.value.triggerErrorCodes = uniqueCodes(cfg.value.triggerErrorCodes)
  const next = clone(cfg.value)
  if (next.moveBeforeDetection) next.reviewTestGroup = false
  emit('save', next)
}
</script>

<template>
  <form class="settings" @submit.prevent="save">
    <header ref="savebar" class="savebar" :class="{ floating: dirty }">
      <div class="savebar-text">
        <h2>检测参数</h2>
        <p>保存后对新任务生效。</p>
      </div>
      <div class="savebar-actions">
        <span class="save-state" aria-live="polite"><Transition name="ui-fade" mode="out-in"><span v-if="dirty" key="dirty" class="pill dot tone-warning">有未保存的修改</span><span v-else key="saved" class="saved"><Check :size="14" aria-hidden="true" />已保存</span></Transition></span>
        <ZButton type="primary" :loading="pending==='save'" :disabled="busy || importing" @click="save"><template #icon><Save :size="15" /></template>保存全部参数</ZButton>
      </div>
    </header>

    <nav class="section-nav" aria-label="参数分区">
      <div v-for="group in sectionGroups" :key="group.label" class="nav-group" role="group" :aria-label="group.label">
        <h3>{{ group.label }}</h3>
        <button v-for="item in group.items" :key="item.key" type="button" :class="item.key"
          :aria-controls="id('panel')"
          :aria-current="currentSection === item.key ? 'location' : undefined"
          @click="showSection(item.key)">
          <span class="panel-icon"><component :is="item.icon" :size="15" aria-hidden="true" /></span>{{ item.label }}
        </button>
      </div>
    </nav>
    <div :id="id('panel')" class="section-list">
    <div v-if="cfg.reviewTestGroup" class="notice review-actions tone-warning block" role="status">
      <TriangleAlert :size="15" />
      <span>待测试分组和未降智自动移回已改为四种触发方式共用。升级时已关闭这两项。请核对保留的分组，按需开启并保存。</span>
      <ZButton v-if="currentSection !== 'actions'" size="small" @click="showSection('actions')">核对待测试分组</ZButton>
      <ZButton v-else size="small" @click="cfg.reviewTestGroup=false">已核对分组</ZButton>
    </div>
    <div v-if="cfg.reviewScheduleActions" class="notice review-actions tone-warning block" role="status">
      <TriangleAlert :size="15" />
      <span>旧计划已改用全局检测参数。确认降智后自动移组当前{{ cfg.autoMoveGroup ? '开启' : '关闭' }}。请核对降智目标和正常分组。</span>
      <ZButton v-if="currentSection !== 'actions'" size="small" @click="showSection('actions')">核对降智处理</ZButton>
      <ZButton v-else size="small" @click="cfg.reviewScheduleActions=false">已核对，保存后不再提示</ZButton>
    </div>
    <div v-if="cfg.triggerPaused" class="notice tone-warning block">
      <TriangleAlert :size="15" /><span>旧版配置迁移后，日志触发和被动复测已暂停，规则仍保留。请核对主动检测方法、账户处理与计划。</span>
      <ZButton size="small" @click="cfg.triggerPaused=false">保存后恢复触发</ZButton>
    </div>
    <section v-if="currentSection==='schedule' && !editing" ref="panel" class="panel schedule" tabindex="-1" :aria-labelledby="id('schedule')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><CalendarClock :size="17" /></span><div><h3 :id="id('schedule')">定时检测</h3>
          <p>已启用 {{ cfg.schedules?.filter(p=>p.schedule.enabled).length }} 个计划 · 下次执行 {{ date(nextDue) }}</p>
        </div></div>
        <ZButton type="primary" @click="newPlan()">新建计划</ZButton>
      </div>
      <p class="help">同一账户已有排队、检测或处理中的任务时跳过本次计划。多个计划同时命中时，优先级数字大的先执行，同级按列表顺序执行。定时检测不受被动和日志冷却限制。</p>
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
          <span class="pill tone-primary">{{ selectedMethods.map(m => detectionMethodLabels[m]).join(' → ') }}</span>
        </div>
        <div class="plan-line help">
          <span v-if="accountsReady">当前匹配 {{ accounts.filter(a=>matchesSchedule(a,p.schedule)).length }} 个账户</span>
          <span v-else>待获取账户列表后显示匹配数</span>
          <span>上次执行 {{ date(scheduleStates[p.id]?.lastRunAt) }}</span>
          <span>下次执行 {{ date(scheduleStates[p.id]?.nextDue) }}</span>
        </div>
        <div v-if="scheduleStates[p.id]?.lastRunAt" class="help">
          上次匹配 {{ scheduleStates[p.id].matched }} · 提交 {{ scheduleStates[p.id].submitted }} · 已有任务 {{ scheduleStates[p.id].busy }} · 重叠跳过 {{ scheduleStates[p.id].overlap }}
        </div>
        <div v-if="scheduleStates[p.id]?.error" class="notice tone-danger block">{{ scheduleStates[p.id].error }}</div>
        <div class="plan-line">
          <ZButton size="small" :disabled="!accountsReady || dirty || busy || !cfg.keyId" :loading="pending===`run:${p.id}`" @click="emit('run',p.id)">立即执行</ZButton>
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
      </div>
    </div>
    <section v-if="editing" class="panel schedule">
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
          <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="editing.schedule.filter.plans" multiple clearable collapse-tags :disabled="!accountsReady" :options="planOptions" placeholder="全部订阅" aria-label="定时订阅筛选" /></div>
          <div class="field"><span class="field-label">账户状态</span><ZSelect v-model="editing.schedule.filter.status" :options="statusOptions" aria-label="定时状态筛选" /></div>
          <div class="field"><span class="field-label">分组</span><ZSelect v-model="editing.schedule.filter.groups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="定时分组筛选" /></div>
          <div class="field"><span class="field-label">账户关键词</span><ZInput v-model="editing.schedule.filter.keyword" placeholder="名称、邮箱或ID" aria-label="定时关键词" /></div>
        </template>
        <div v-else class="field span-all">
          <div class="field-row">
            <label class="field-label" :for="id('ids')">固定账户列表</label>
            <span class="pill tone-neutral">已保存 {{ editing.schedule.accountIds.length }} 个账户</span>
            <ZButton size="small" :disabled="!accountsReady || !selected.length" @click="editing.schedule.accountIds = [...selected]">使用账户页所选（{{ selected.length }}）</ZButton>
          </div>
          <textarea :id="id('ids')" class="control mono" :value="editing.schedule.accountIds.join('\n')" rows="3" placeholder="每行一个账户ID" spellcheck="false" @input="editing.schedule.accountIds = ($event.target as HTMLTextAreaElement).value.split(/\s+/).filter(Boolean)" />
        </div>
      </div>
      <details v-if="accountsReady" class="plan-preview disclosure">
        <summary>预览匹配账户（{{ preview.length }}）</summary>
        <div v-for="a in preview" :key="a.id">{{ a.email || a.name }} · {{ a.id }}</div>
      </details>
      <span class="help">动态范围在每次执行时重新匹配，每次最多提交 500 个已启用的 OpenAI 账户。</span>
      <span v-if="accountsReady && preview.length>500" class="notice tone-warning block">匹配超过 500 个账户，请缩小范围。</span>
    </section>

    <section v-if="currentSection === 'manual'" ref="panel" class="panel manual" tabindex="-1" :aria-labelledby="id('manual')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><MousePointerClick :size="17" /></span><div><h3 :id="id('manual')">手动触发</h3><p>在账户页点击「检测」或「检测所选」时生效。</p></div></div>
      </div>
      <div class="field">
        <ZSwitch v-model="confirmBeforeDetect" label="手动检测前弹出确认窗口" />
        <span class="help">关闭后直接加入检测队列。计量 Key、检测方法和移组设置均沿用「检测进程」。</span>
      </div>
    </section>

    <!-- 1. Request -->
    <section v-if="currentSection === 'request'" ref="panel" class="panel request" tabindex="-1" :aria-labelledby="id('request')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><SlidersHorizontal :size="17" /></span><div><h3 :id="id('request')">检测请求</h3><p>三种方法共用以下设置。指纹模型和采样参数可在「降智检测」中单独设置。</p></div></div>
        <ZButton size="small" @click="showFingerprintModel()">设置指纹模型</ZButton>
      </div>
      <div class="grid">
        <div class="field"><span class="field-label">计量 Key</span><ZSelect v-model="cfg.keyId" :options="keyOptions" placeholder="选择已有 Key" aria-label="计量Key" /></div>
        <div class="field">
          <ZSwitch v-model="cfg.adaptiveConcurrency" label="自适应并发与过载退避" />
          <span class="help">读取账户和计量 Key 的实时队列。出现等待时串行检测，负载高时降低并发。快照不可用时沿用过载退避。关闭时使用固定并发和间隔。</span>
        </div>
        <div v-for="f in requestNumbers" :key="f.key" class="field">
          <label class="field-label" :for="id(f.key)">{{ f.label }}</label>
          <input :id="id(f.key)" class="control" type="number" :min="f.min" :max="f.max" :step="f.step" :value="cfg[f.key]" :aria-describedby="id(`${f.key}-help`)" @input="number($event, f.key)">
          <span :id="id(`${f.key}-help`)" class="help" :class="{ detail: f.detail }" :title="f.detail">{{ f.help }}<Info v-if="f.detail" :size="12" class="help-icon" /></span>
        </div>
      </div>
    </section>

    <!-- 2. Verdict rules -->
    <section v-if="currentSection === 'rules'" ref="panel" class="panel rules" tabindex="-1" :aria-labelledby="id('rules')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><ShieldAlert :size="17" /></span><div><h3 :id="id('rules')">降智检测</h3><p>勾选至少一种初检方法。修改参数不会改变勾选状态。</p></div></div>
        <div class="panel-actions"><ZButton :disabled="busy" title="阈值 20% / 90%，确认 1 轮，复测 1 次，失败重试 4 次，保留账户调度，间隔 10 秒，监听过载错误码" @click="useDefaults"><template #icon><RotateCcw :size="14" /></template>使用默认规则</ZButton></div>
      </div>
      <div v-if="rulesNotice" class="notice tone-info block" role="status"><Info :size="15" /><span>{{ rulesNotice }}</span></div>

      <div class="field rule-field detection-method-field">
        <span :id="id('method')" class="field-label">检测方法</span>
        <div class="method-options" role="group" :aria-labelledby="id('method')">
          <label v-for="option in methodOptions" :key="option.value" class="method-option" :class="{ selected: selectedMethods.includes(option.value) }">
            <span class="field-row">
              <input type="checkbox" :aria-label="option.label" :aria-describedby="id(option.value + '-help')"
                :checked="selectedMethods.includes(option.value)" :disabled="selectedMethods.length === 1 && selectedMethods[0] === option.value"
                @change="toggleMethod(option.value)">
              {{ option.label }}
              <span v-if="cfg.confirmationMethod === option.value" class="pill sm tone-primary">复检</span>
            </span>
            <span class="method-model">{{ option.value === 'fingerprint' ? '指定模型' : '固定模型' }} <b class="mono">{{ detectionModel(cfg, option.value) || '待填写' }}</b></span>
            <span :id="id(option.value + '-help')" class="help">{{ methodHelp[option.value] }}</span>
          </label>
        </div>
      </div>

      <div class="grid method-flow">
        <div class="field">
          <span :id="id('method-order')" class="field-label">检测顺序</span>
          <ol class="method-order" :aria-labelledby="id('method-order')">
            <li v-for="(method, index) in selectedMethods" :key="method">
              <span>{{ index + 1 }}. {{ detectionMethodLabels[method] }}</span>
              <template v-if="selectedMethods.length > 1">
                <ZButton size="small" :disabled="index === 0" :aria-label="'上移' + detectionMethodLabels[method]" @click="moveMethod(index, -1)"><ArrowUp :size="14" /></ZButton>
                <ZButton size="small" :disabled="index === selectedMethods.length - 1" :aria-label="'下移' + detectionMethodLabels[method]" @click="moveMethod(index, 1)"><ArrowDown :size="14" /></ZButton>
              </template>
            </li>
          </ol>
        </div>
        <div class="field">
          <span class="field-label">确认降智前的复检方法</span>
          <ZSelect v-model="confirmationMethod" :options="confirmationOptions" aria-label="确认降智前的复检方法" />
          <span class="help">任一初检方法达到连续确认轮数后，如指定了复检，复检也命中才确认降智。复检方法无需勾选为初检。</span>
        </div>
      </div>

      <details class="disclosure rule-fold" :open="fingerprintOpen" @toggle="fingerprintOpen = ($event.target as HTMLDetailsElement).open">
        <summary><strong>指纹检测参数</strong><span class="help">{{ cfg.requestModel.trim() || '待填写模型' }} · 每轮 {{ cfg.challengesPerRound }} 个挑战</span></summary>
        <div class="grid fingerprint-fields">
          <div class="field">
            <label class="field-label" :for="id('model')">指纹检测模型</label>
            <ZInput :id="id('model')" v-model="cfg.requestModel" placeholder="gpt-6.1-sol" aria-label="指纹检测模型" />
            <span class="help">手动输入模型名或从目录选择。指纹初检和复检均使用此模型。</span>
          </div>
          <div class="field">
            <span class="field-label">从模型目录选择</span>
            <div class="inline-control">
              <ZSelect :model-value="models.includes(cfg.requestModel) ? cfg.requestModel : undefined"
                :options="modelOptions" :disabled="!models.length" @update:model-value="value => { if (value) cfg.requestModel = value }"
                placeholder="读取后选择模型" aria-label="模型目录" />
              <ZButton :disabled="!cfg.keyId" :loading="loadingModels" @click="fetchModels"><template #icon><RefreshCw :size="14" /></template>读取目录</ZButton>
            </div>
            <span v-if="!cfg.keyId" class="help">请先在「检测请求」选择计量 Key。</span>
          </div>
          <div class="field">
            <label class="field-label" :for="id('temperature')">temperature</label>
            <input :id="id('temperature')" class="control" :value="cfg.temperature ?? ''" type="number" min="0" max="2" step="0.1" placeholder="模型默认" :aria-describedby="id('temperature-help')" @input="cfg.temperature = ($event.target as HTMLInputElement).value === '' ? null : Number(($event.target as HTMLInputElement).value)">
            <span :id="id('temperature-help')" class="help">0–2，留空使用模型默认值。</span>
          </div>
          <div class="field"><span class="field-label">推理强度</span><ZSelect v-model="cfg.reasoningEffort" :options="effortOptions" aria-label="推理强度" /></div>
          <div v-for="f in fingerprintNumbers" :key="f.key" class="field">
            <label class="field-label" :for="id(f.key)">{{ f.label }}</label>
            <input :id="id(f.key)" class="control" type="number" :min="f.min" :max="f.max" :step="f.step" :value="cfg[f.key]" :aria-describedby="id(`${f.key}-help`)" @input="number($event, f.key)">
            <span :id="id(`${f.key}-help`)" class="help" :class="{ detail: f.detail }" :title="f.detail">{{ f.help }}<Info v-if="f.detail" :size="12" class="help-icon" /></span>
          </div>
          <div class="field span-all">
            <label class="field-label" :for="id('aliases')">模型别名</label>
            <textarea :id="id('aliases')" v-model="aliases" class="control mono" rows="2" placeholder="my-luna=gpt-5.6-luna" spellcheck="false" :aria-describedby="id('aliases-help')" />
            <span :id="id('aliases-help')" class="help">每行填写一条 <code>请求名称=指纹库模型ID</code>。别名仅用于判定，不会修改发给上游的模型名。</span>
          </div>
        </div>
        <div class="field rule-field">
          <span :id="id('rule')" class="field-label">降智判定规则</span>
          <ZSegmented v-model="cfg.degradeRule" :options="ruleOptions" :aria-labelledby="id('rule')" aria-label="降智判定规则" />
          <span v-if="cfg.degradeRule === 'degraded_model'" class="help">最高候选在下方名单内时计为命中。指纹检测模型本身在名单内时不判定。</span>
          <span v-else class="help">最高候选与目标模型 <b class="mono">{{ targetModel }}</b> 不一致即视为降智（目标模型为请求模型经别名映射后的结果，需在当前指纹库内）。
            <b v-if="!targetInBank" class="text-danger">当前目标模型不在指纹库中，请在别名中映射到库内模型。</b></span>
        </div>

        <div v-if="cfg.degradeRule === 'degraded_model'" class="models" role="group" :aria-labelledby="id('models')">
          <div class="models-head">
            <span :id="id('models')" class="field-label">降级模型名单</span>
            <span class="pill" :class="cfg.degradedModels.length ? 'tone-primary' : 'tone-danger'">已选 {{ cfg.degradedModels.length }} / {{ banks.active.models.length }}</span>
            <span class="help">点选即可加入或移出名单，至少选择 1 个。</span>
          </div>
          <div v-for="fam in modelFamilies" :key="fam.family" class="family">
            <span class="family-name" :class="{ 'text-warning': fam.missing }">{{ fam.name }}</span>
            <div class="chips">
              <label v-for="m in fam.models" :key="m.value" class="chip" :class="{ on: cfg.degradedModels.includes(m.value), missing: fam.missing }" :title="fam.missing ? '当前指纹库不存在此模型，保存前请移出' : m.value">
                <input type="checkbox" class="visually-hidden" :checked="cfg.degradedModels.includes(m.value)" @change="toggleModel(m.value, ($event.target as HTMLInputElement).checked)">
                <span class="tick"><Check v-if="cfg.degradedModels.includes(m.value)" :size="10" :stroke-width="3.5" /></span>{{ m.label }}
              </label>
            </div>
          </div>
        </div>
      </details>
      <details class="disclosure rule-fold" :open="generalOpen" @toggle="generalOpen = ($event.target as HTMLDetailsElement).open">
        <summary><strong>通用设置</strong><span class="help">连续确认 {{ cfg.confirmationRounds }} 轮 · 失败重试 {{ cfg.failureRetries }} 次</span></summary>
        <div class="grid">
          <div v-for="f in ruleNumbers" :key="f.key" class="field">
            <label class="field-label" :for="id(f.key)">{{ f.label }}</label>
            <input :id="id(f.key)" class="control" type="number" :min="f.min" :max="f.max" :step="f.step" :value="cfg[f.key]" :aria-describedby="id(`${f.key}-help`)" @input="number($event, f.key)">
            <span :id="id(`${f.key}-help`)" class="help">{{ f.help }}</span>
          </div>
          <div class="field span-all">
            <span class="field-label">请求被拒绝后的处理</span>
            <ZSelect v-model="cfg.requestRejectedAction" :options="rejectedOptions" aria-label="请求被拒绝后的处理" />
            <span class="help">仅在宿主明确报告上游账户凭据失效且重试耗尽时生效。计量 Key、策略、额度或参数错误不会停用账户。保留调度时，已启用的定时或日志触发可在下次继续检测；停止调度后需在宿主手动恢复。此项独立于确认降智后的处理。</span>
          </div>
        </div>
      </details>
    </section>

    <!-- Shared account actions -->
    <section v-if="currentSection === 'actions'" ref="panel" class="panel actions" tabindex="-1" :aria-labelledby="id('actions')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><UserX :size="17" /></span><div><h3 :id="id('actions')">降智处理</h3><p>手动、被动、日志和定时检测共用以下设置。</p></div></div>
      </div>
      <div class="action-section span-all" role="group" :aria-labelledby="id('destinations')">
        <h4 :id="id('destinations')"><FolderOpen :size="16" />分组设置</h4>
        <div class="action-box destinations">
          <div class="field">
            <span class="field-label">待测试分组</span>
            <ZSelect v-model="cfg.pendingGroupId" :options="pendingOptions" placeholder="选择已有分组" aria-label="待测试分组" />
            <span class="help">检测前移入，请核对计量 Key 权限</span>
          </div>
          <div class="field">
            <span class="field-label">降智目标分组</span>
            <ZSelect v-model="cfg.targetGroupId" :options="targetOptions" placeholder="选择已有分组" aria-label="降智目标分组" />
            <span class="help">手动和自动「移入降智」共用</span>
          </div>
          <div class="field">
            <span class="field-label">正常分组</span>
            <ZSelect v-model="normalSelection" multiple clearable :options="normalOptions" placeholder="选择一个或多个分组" aria-label="正常分组" />
            <span class="help">移回正常时加入全部所选分组</span>
          </div>
        </div>
        <p class="help">移组会替换账户的全部分组。首次移入待测试组或降智组前会保存原分组，复测时保留这份记录。</p>
        <span v-if="restoreError" class="help text-danger field-error" role="status"><CircleAlert :size="12" aria-hidden="true" />{{ restoreError }}</span>
      </div>

      <div class="action-section" role="group" :aria-labelledby="id('before')">
        <h4 :id="id('before')"><Activity :size="16" />检测前与未降智时</h4>
        <div class="action-box">
          <div class="action-row">
            <ZSwitch v-model="cfg.moveBeforeDetection" label="检测前移入待测试分组" />
            <span class="help">移组成功后才发送请求。失败、取消或证据不足时，账户留在待测试组。</span>
          </div>
          <div class="action-row">
            <ZSwitch v-model="cfg.autoRestore" :disabled="!cfg.moveBeforeDetection" label="未降智时自动移回" />
            <span class="help">{{ cfg.moveBeforeDetection ? '仅在明确判定未降智且账户仍在待测试组时执行。' : '需先开启检测前移组。' }}</span>
          </div>
        </div>
      </div>

      <div class="action-section" role="group" :aria-labelledby="id('degraded')">
        <h4 :id="id('degraded')"><ShieldAlert :size="16" class="text-danger" />确认降智后</h4>
        <div class="action-box">
          <div class="action-row">
            <ZSwitch v-model="cfg.autoMoveGroup" label="确认降智后移入指定分组" />
            <span class="help">关闭后仍可手动移入降智目标分组。</span>
          </div>
          <div class="action-row">
            <ZSwitch v-model="cfg.autoDisable" label="确认降智后自动关闭该账户调度" />
            <span class="help" :class="{ 'text-warning': cfg.autoDisable }">关闭调度后，定时计划会跳过该账户，需在宿主中手动恢复调度。</span>
          </div>
        </div>
      </div>

      <div class="action-section span-all" role="group" :aria-labelledby="id('return-targets')">
        <h4 :id="id('return-targets')"><Undo2 :size="16" />移回目标</h4>
        <div class="action-box">
          <div class="action-row target-row">
            <span class="field-label" :id="id('restore')">自动移回目标</span>
            <ZSegmented v-model="autoTarget" :disabled="!cfg.autoRestore" :options="restoreOptions" :aria-labelledby="id('restore')" />
            <span class="help">{{ cfg.autoRestore ? '用于未降智时自动移回。' : '开启「未降智时自动移回」后可设置。' }}</span>
          </div>
          <div class="action-row target-row">
            <span class="field-label" :id="id('manual-target')">手动移回目标</span>
            <ZSegmented v-model="manualTarget" :options="restoreOptions" :aria-labelledby="id('manual-target')" />
            <span class="help">账户列表中的「{{ cfg.manualRestoreOriginal ? '移回原分组' : '移回正常' }}」适用于单个和批量操作。</span>
          </div>
        </div>
        <p v-if="cfg.manualRestoreOriginal || (cfg.autoRestore && cfg.restoreOriginal)" class="help">按账户恢复原分组，包括未分组。无历史原分组信息时会报错，账户分组保持不变。</p>
        <p v-if="!cfg.manualRestoreOriginal && !normalSelection.length" class="help">尚未选择正常分组，单个账户的「移回正常」按钮将隐藏。</p>
      </div>
    </section>

    <section v-if="currentSection === 'passive'" ref="panel" class="panel passive" tabindex="-1" :aria-labelledby="id('passive')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><Activity :size="17" /></span><div>
          <h3 :id="id('passive')">被动检测</h3>
        </div></div>
        <div class="passive-actions">
          <PassiveHelp :cooldown="cfg.triggerCooldownMinutes" />
          <ZSwitch v-model="passive.enabled" label="启用被动检测" />
        </div>
      </div>
      <div class="grid">
        <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="passive.plans" multiple clearable collapse-tags :disabled="!accountsReady" :options="planOptions" placeholder="全部订阅" aria-label="被动检测订阅筛选" /></div>
        <div class="field"><span class="field-label">分组</span><ZSelect v-model="passive.groups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="被动检测分组筛选" /></div>
      </div>
      <div class="plan-line">
        <strong>检测内容</strong>
        <ZButton size="small" :disabled="!cfg.keyId" :loading="loadingModels" @click="fetchModels">获取模型列表</ZButton>
        <ZButton size="small" :disabled="passive.rules.length >= 128" @click="addRule">添加模型</ZButton>
      </div>
      <p class="help rule-notes">每行一个模型。HTTP 和 WS 分开设置。例如，WS 填 0.98 时，返回的 top_p 接近 0.98 就复测。留空时不靠该值触发。</p>
      <datalist :id="id('passive-models')"><option v-for="m in models" :key="m" :value="m" /></datalist>
      <div class="passive-rules">
        <div v-for="(rule,i) in passive.rules" :key="i" class="passive-rule">
          <label class="field">
            <span class="field-label">上游模型</span>
            <input v-model.trim="rule.model" class="control" :list="id('passive-models')" :aria-label="'上游模型 '+(i+1)" placeholder="输入或选择模型" maxlength="128" required>
          </label>
          <div class="field">
            <span class="field-label">HTTP 安全缓冲</span>
            <ZSelect v-model="rule.safety" :options="safetyOptions" :aria-label="'HTTP 安全缓冲 '+(i+1)" />
          </div>
          <label v-for="field in sampleFields" :key="field.key" class="field">
            <span class="field-label">{{ field.label }}</span>
            <input class="control" type="number" :aria-label="field.label+' '+(i+1)" :value="rule[field.key]" min="0" max="1" step="any" placeholder="不检查" @input="setSample(rule,field.key,$event)">
          </label>
          <ZButton size="small" variant="text" :aria-label="'删除模型规则 '+(i+1)" @click="passive.rules.splice(i,1)">删除</ZButton>
        </div>
      </div>
      <p v-if="passiveError" role="alert" class="help text-danger">{{ passiveError }}</p>
    </section>

    <!-- 4. Request log trigger -->
    <section v-if="currentSection === 'trigger'" ref="panel" class="panel trigger" tabindex="-1" :aria-labelledby="id('trigger')">
      <div class="panel-head">
        <div class="panel-title"><span class="panel-icon"><BellRing :size="17" /></span><div><h3 :id="id('trigger')">请求日志触发</h3><p>请求出现下方错误码时，自动为符合条件的账户安排检测。</p></div></div>
        <div v-if="triggerState" class="panel-actions"><span class="pill dot" :class="triggerState.tone">{{ triggerState.text }}</span></div>
      </div>
      <div class="grid">
        <div class="field">
          <label class="field-label" :for="id('codes')">触发错误码</label>
          <input :id="id('codes')" v-model="codesText" class="control" placeholder="例如 503, server_is_overloaded" :aria-describedby="id('codes-help')" :aria-invalid="invalidCodes.length > 0 || undefined">
          <span v-if="invalidCodes.length" :id="id('codes-help')" class="help text-danger field-error"><CircleAlert :size="12" aria-hidden="true" />无效错误码 · {{ invalidCodes.join('、') }}</span>
          <span v-else :id="id('codes-help')" class="help">可混填 100–599 的 HTTP 状态码和上游错误码，用逗号或空格分隔，最多 32 个。留空仅关闭错误码触发。</span>
        </div>
        <div v-if="errorTrigger" class="field span-all">
          <span class="field-label">运行状态</span>
          <dl class="stats">
            <div><dt>最近检查</dt><dd class="tabular">{{ date(errorTrigger.checkedAt) }}</dd></div>
            <div><dt>最近命中</dt><dd v-if="errorTrigger.matchedAt" :title="`${errorTrigger.matchedAccount || '未知账户'} · ${errorTrigger.matchedCode} · ${date(errorTrigger.matchedAt)}`">{{ errorTrigger.matchedAccount || '未知账户' }} · <b>{{ errorTrigger.matchedCode }}</b> · <span class="tabular">{{ date(errorTrigger.matchedAt) }}</span></dd><dd v-else class="muted">暂无</dd></div>
            <div><dt>累计触发</dt><dd class="tabular">{{ errorTrigger.matchedTotal }} 次</dd></div>
          </dl>
        </div>
        <div class="field"><span class="field-label">订阅类型</span><ZSelect v-model="cfg.triggerPlans" multiple clearable collapse-tags :disabled="!accountsReady" :options="planOptions" placeholder="全部订阅" aria-label="日志触发订阅筛选" /></div>
        <div class="field"><span class="field-label">分组</span><ZSelect v-model="cfg.triggerGroups" multiple clearable collapse-tags :options="groupOptions" placeholder="全部分组" aria-label="日志触发分组筛选" /></div>
        <p class="help">每项可多选，留空表示不限。两项都设置时，账户须同时符合订阅类型和分组条件。</p>
      </div>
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
        <p>此操作会清空所有定时计划和在线指纹库，切回 2.2.1 内置库。保留首个旧版支持的方法，仅启用 top_p 时改用指纹检测。复检与被动检测配置将清除。仅在降级插件前使用，请先导出配置。</p>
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

.manual { --icon-color: #007aa6; }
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
.nav-group { display: grid; gap: 2px; }
.nav-group + .nav-group { margin-top: 12px; padding-top: 10px; border-top: 1px solid var(--separator); }
.nav-group h3 { margin: 0 0 4px 10px; color: var(--label-2); font-size: 13px; font-weight: 600; }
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
.passive-actions { display:flex; align-items:center; gap:14px; flex-wrap:wrap; }
.passive > .plan-line { margin: 20px 0 12px; }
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
@container (max-width: 300px) {
  .passive-rule { grid-template-columns:repeat(2,minmax(0,1fr)); }
  .passive-rule .field:nth-child(2) { grid-column:1 / -1; }
  .passive-rule .field:first-child { grid-area:1 / 1 / 2 / -1; padding-right:56px; }
  .passive-rule > button { grid-area:1 / 2; justify-self:end; }
}
.rule-notes { margin-bottom:8px; }
.trigger { --icon-color: #f08a12; }
.schedule { --icon-color: #1f9d6d; }
.bank { --icon-color: #5b63d3; }
.backup { --icon-color: #7c8692; }
.panel-icon { background: var(--icon-color); color: white; border-radius: 8px; }

@media(max-width: 1050px) {
  .settings { grid-template-columns: minmax(0,1fr); gap: 12px; }
  .section-nav { position: static; grid-template-columns: repeat(3, minmax(0,1fr)); gap: 10px; max-height: none; overflow: visible; align-items: start; }
  .nav-group + .nav-group { margin: 0; padding: 0; border: none; }
  .nav-group { gap: 4px; }
  .section-nav button { padding: 6px 12px 6px 8px; gap: 8px; font-size: 13px; background: var(--surface); box-shadow: var(--shadow-card); }
  .section-nav button:hover { background: color-mix(in srgb, var(--label) 4%, var(--surface)); }
}
@media(max-width: 600px) {
  .section-nav { gap: 6px; }
  .nav-group h3 { text-align: center; margin: 0 0 2px; }
  .section-nav button { justify-content: center; gap: 4px; padding: 6px 0; font-size: 12px; text-align: center; }
  .section-nav .panel-icon { width: 18px; height: 18px; border-radius: 5px; }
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
/* ---------- Fields ---------- */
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
/* Scannable groups, with the control at the trailing edge of each row. */
.panel.actions { display: grid; grid-template-columns: minmax(0, 1fr); gap: 20px; }
.actions .panel-head { grid-column: 1 / -1; margin: 0; }
.action-section { min-width: 0; }
@media (min-width: 1024px) {
  .panel.actions { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .action-section:not(.span-all) { display: grid; grid-row: span 3; grid-template-rows: subgrid; row-gap: 0; }
  .action-section:not(.span-all) .action-box { display: grid; grid-row: span 2; grid-template-rows: subgrid; row-gap: 0; }
  .action-row { align-content: start; }
}
.action-section h4 { display: flex; align-items: center; gap: 8px; margin: 0 0 8px 4px; font-weight: 600; }
.action-section h4 svg:not(.text-danger) { color: var(--label-2); }
.action-section > .help { margin: 6px 4px 0; }
.action-box { padding-inline: 16px; border-radius: var(--radius-md); background: var(--surface-fill); }
.destinations { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 210px), 1fr)); gap: 16px; padding-block: 16px; }
.action-row { display: grid; align-items: center; gap: 4px 16px; padding: 10px 0; font-size: var(--text-control); }
.action-row + .action-row { border-top: 1px solid var(--separator); }
.action-row :deep(label) { flex-direction: row-reverse; justify-content: space-between; min-height: 32px; }
.action-row :deep(label > span:last-child) { white-space: normal; line-height: 1.5; }
.action-row .help { padding-right: 52px; }
.target-row { display: flex; flex-wrap: wrap; gap: 8px 16px; justify-content: space-between; }
.target-row .help { flex: 1 0 100%; padding: 0; }
@media (min-width: 1024px) {
  .target-row .help { flex: 1; order: 1; }
  .target-row :deep([role=radiogroup]) { order: 2; }
}
.target-row :deep([role=radiogroup]) { background: var(--fill-2); }
@media (pointer: coarse) { .action-row :deep(label) { min-height: 44px; } }
@media (max-width: 599px) {
  .action-box { padding-inline: 12px; }
  .action-row .help { padding: 0; }
  .target-row :deep([role=radiogroup]) { width: 100%; }
}
.rule-fold { margin-top: 16px; }
.rule-fold > summary { gap: 12px; min-height: 48px; padding: 12px 16px; background: var(--surface-fill); border-radius: var(--radius-md); }
.rule-fold > summary strong { font-weight: 600; }
.rule-fold > summary .help { margin-left: auto; text-align: right; overflow-wrap: anywhere; }
.rule-fold[open] > summary { margin-bottom: 16px; }
@media (max-width: 599px) {
  .rule-fold > summary { flex-wrap: wrap; row-gap: 2px; }
  .rule-fold > summary .help { flex-basis: 100%; margin-left: 22px; text-align: left; }
}
.rule-field { margin-bottom: 16px; }
.detection-method-field { gap: 8px; margin-bottom: 20px; }
.method-options { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
.method-option {
  display: flex; flex-direction: column; gap: 8px; padding: 14px; min-width: 0;
  border-radius: var(--radius-md); border: 1px solid var(--separator-strong); overflow-wrap: anywhere;
}
.method-option.selected { border-color: var(--accent); background: var(--accent-tint); }
.method-option .field-row { gap: 8px; min-height: 24px; font-weight: 500; }
.method-option input { margin: 0; width: 16px; height: 16px; accent-color: var(--accent); cursor: inherit; }
.method-option .pill { margin-left: auto; }
.method-option:has(input:enabled) { cursor: pointer; }
.method-option:has(input:focus-visible) { outline: 3px solid var(--focus-ring); outline-offset: 2px; }
@media (hover: hover) {
  .method-option:has(input:enabled):hover { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
  .rule-fold > summary:hover { background: var(--fill-2); }
}
.method-option:has(input:enabled):active, .rule-fold > summary:active { background: var(--accent-tint-strong); }
.method-model { font-size: 12px; color: var(--label-2); }
.method-model b { color: var(--label); font-weight: 500; }
.fingerprint-fields { margin-bottom: 20px; }
.fingerprint-fields .field, .method-flow .field { min-width: 0; }
@media (min-width: 600px) { .rules .method-flow { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
@media (max-width: 799px) { .method-options { grid-template-columns: minmax(0, 1fr); gap: 8px; } }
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
