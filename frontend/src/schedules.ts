import { detectionFields, type Account, type Config, type DetectionConfig, type SchedulePlan } from './types'

export function copyDetection(config: Config): DetectionConfig {
  return JSON.parse(JSON.stringify(Object.fromEntries(detectionFields.map(k => [k, config[k]]))))
}

type NormalGroups = Pick<Config, 'normalGroupId' | 'normalGroupIds'>

// The backend keeps one selection in normalGroupId and several in normalGroupIds.
export function normalGroups(c: NormalGroups): string[] {
  return c.normalGroupIds?.length ? c.normalGroupIds : c.normalGroupId ? [c.normalGroupId] : []
}

/** The settings form edits the list only; saving collapses a single selection again. */
export function useNormalGroupList(c: NormalGroups) {
  c.normalGroupIds = normalGroups(c)
  c.normalGroupId = ''
}

export function emptySchedule(): Config['schedule'] {
  return {
    enabled: false, kind: 'interval', intervalMinutes: 1440, time: '03:00',
    timezone: 'UTC', scope: 'filter', accountIds: [],
    filter: { plan: '', plans: [], group: '', groups: [], status: '', keyword: '' },
  }
}

export function matchesSchedule(a: Account, s: Config['schedule']) {
  if (!a.enabled || !a.supported) return false
  if (s.scope === 'ids') return s.accountIds.includes(a.id)
  const f = s.filter
  return (!f.plans.length || f.plans.some(p => p.toLowerCase() === (a.planType || 'unknown').toLowerCase()))
    && (!f.groups.length || f.groups.some(g => g === '__ungrouped__' ? !a.groups.length : a.groups.some(v => v.id === g)))
    && (!f.status || f.status === a.status)
    && `${a.name} ${a.email || ''} ${a.id}`.toLowerCase().includes(f.keyword.trim().toLowerCase())
}

export function normalizeSchedules(c: Config) {
  c.schedules ??= []
  if (!c.schedules.length && c.schedule.enabled) {
    c.schedules.push({id:'legacy',name:'默认定时计划',priority:0,schedule:c.schedule,detection:copyDetection(c),autoRestore:false})
  }
  c.schedule = emptySchedule()
  for (const p of c.schedules) {
    const f = p.schedule.filter
    if (!f.plans?.length) f.plans = f.plan ? [f.plan] : []
    if (!f.groups?.length) f.groups = f.group ? [f.group] : []
    f.plan = f.group = ''
  }
}

export function period(p: SchedulePlan) {
  const s = p.schedule
  if (s.kind === 'daily') return `每日 ${s.time} · ${s.timezone}`
  return s.intervalMinutes % 60 === 0 ? `每 ${s.intervalMinutes / 60} 小时` : `每 ${s.intervalMinutes} 分钟`
}
