import type { PassiveStatus, Account, Banks, Config, ErrorTrigger, Group, Job, Report, ScheduleState, ScheduleStates } from './types'

export async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const host = window.codexProxyPlugin
  if (!host || host.version !== 2) throw new Error('请从 Codex Proxy RS 的插件页面打开')
  const [route, query] = path.split('?')
  // 大列表按正文大小分页；快照变化时从头读取，避免进度刷新拼接不同版本的数据。
  for (let attempt = 0; attempt < 3; attempt++) {
    const params = new URLSearchParams(query)
    let merged: any
    let previousOffset = 0
    let snapshot: string | undefined
    let field: string | undefined
    while (true) {
      const reply = await host.request({ method, path: route!, query: params.toString(), ...(body === undefined ? {} : { contentType: 'application/json', body: JSON.stringify(body) }) })
      let value: any
      try { value = JSON.parse(new TextDecoder().decode(reply.body)) } catch { throw new Error('插件响应格式无效') }
      if (reply.status === 409 && value?.error?.code === 'pagination_changed' && method === 'GET') break
      if (reply.status < 200 || reply.status >= 300) throw new Error(value?.error?.message || `请求失败（HTTP ${reply.status}）`)
      const page = value.pagination
      if (!page) {
        if (merged) throw new Error('插件分页响应无效')
        return value as T
      }
      if (method !== 'GET' || !['jobs', 'accounts', 'models'].includes(page.field) || !Array.isArray(value[page.field]) || typeof page.snapshot !== 'string') throw new Error('插件分页响应无效')
      if (!merged) {
        merged = value; snapshot = page.snapshot; field = page.field
      } else {
        if (page.snapshot !== snapshot || page.field !== field) throw new Error('插件分页快照无效')
        merged[field!].push(...value[field!])
      }
      if (page.nextOffset === null) {
        delete merged.pagination
        return merged as T
      }
      if (!Number.isSafeInteger(page.nextOffset) || page.nextOffset <= previousOffset) throw new Error('插件分页未前进，请刷新')
      previousOffset = page.nextOffset
      params.set('pageOffset', String(page.nextOffset))
      params.set('pageSnapshot', snapshot!)
    }
  }
  throw new Error('数据正在更新，请稍后重试')
}
export interface Bootstrap { config: Config; configRevision: number; groups: Group[]; keys: { id: string; name: string }[]; jobs: Job[]; banks: Banks; scheduleStates?: ScheduleStates; nextDue: number | null; scheduleError: string | null; errorTrigger?: ErrorTrigger }
export const api = {
  passive: () => request<PassiveStatus>('GET', 'api/passive'),
  resetPassive: (accountId: string, requestId: string) => request<{ok:boolean}>('POST', 'api/passive/reset', {accountId, requestId}),
  bootstrap: () => request<Bootstrap>('GET', 'api/bootstrap'),
  accounts: async () => {
    const accounts: Account[] = []; let offset: number | null = 0
    while (offset !== null) {
      const page: { accounts: Account[]; nextOffset: number | null } = await request('GET', `api/accounts?offset=${offset}`)
      accounts.push(...page.accounts)
      if (page.nextOffset !== null && page.nextOffset <= offset) throw new Error('账户分页未前进，请刷新')
      offset = page.nextOffset
    }
    return { accounts }
  },
  models: (key: string) => request<{ models: string[] }>('GET', `api/models?keyId=${encodeURIComponent(key)}`),
  progress: (since?: string) => request<{ revision: string; changed: boolean; dispatchReady?: boolean; jobs: Job[] | null; scheduleStates?: ScheduleStates; nextDue: number | null; scheduleError: string | null; errorTrigger?: ErrorTrigger }>('GET', `api/progress${since === undefined ? '' : `?since=${encodeURIComponent(since)}`}`),
  jobs: () => request<{ jobs: Job[]; banks: Banks; scheduleStates?: ScheduleStates; nextDue: number | null; scheduleError: string | null; errorTrigger?: ErrorTrigger }>('GET', 'api/jobs'),
  report: (id: string) => request<Report>('GET', `api/report?id=${encodeURIComponent(id)}`),
  save: (config: Config, revision: number) => request<{ revision: number; config: Config }>('POST', 'api/config', { config, revision }),
  previewConfig: (config: unknown) => request<{ config: Config }>('POST', 'api/config/preview', { config }),
  runPlan: (id:string, revision:number, requestId:string) => request<ScheduleState>('POST','api/schedules/run',{id,revision,requestId}),
  downgrade: (revision:number) => request<Banks>('POST','api/banks/downgrade',{revision,confirm:'2.2.1'}),
  submit: (accountIds: string[], requestId: string) => request<{ submitted: string[] }>('POST', 'api/submit', { accountIds, requestId }),
  dispatch: () => request<{ ok: boolean }>('POST', 'api/dispatch', {}),
  cancel: (id?: string, source?: 'manual' | 'schedule' | 'error_code' | 'passive') => request('POST', 'api/cancel', { id, source }),
  delete: (id: string) => request('POST', 'api/delete', { id }),
  deleteMany: (ids: string[]) => request<{ deleted: number; skipped: number }>('POST', 'api/delete', { ids }),
  retryDisable: (id: string) => request('POST', 'api/retry-disable', { id }),
  retryGroup: (id: string) => request('POST', 'api/retry-group', { id }),
  moveAccountGroup: (accountId: string, group: 'normal' | 'degraded') => request<{ moved: boolean }>('POST', `api/move-${group}`, { accountId }),
  moveAccounts: (accountIds: string[], group: 'normal' | 'degraded' | 'original', targetGroupIds: string[]) => request<{ movedIds: string[] }>('POST', `api/move-${group}`, { accountIds, targetGroupIds }),
  bank: (operation: 'check' | 'apply' | 'rollback' | 'builtin') => request<Banks>('POST', `api/banks/${operation}`, {}),
}
export const date = (value: number | string | null | undefined) => value ? new Date(value).toLocaleString('zh-CN', { hour12: false }) : '—'
export const percent = (n: number | null | undefined) => n == null ? '—' : `${(n * 100).toFixed(1)}%`
export const active = (job?: Job) => !!job && ['queued', 'running'].includes(job.status)
export const verdict = (s: string) => ({ degraded: '确认降智', suspected: '疑似降智', low_confidence: '低置信度复测', inconclusive: '证据不足', no_match: '未降智', queued: '排队中', running: '检测中', failed: '检测失败', interrupted: '已中断', cancelled: '已取消', completed: '已完成' }[s] || s || '尚未检测')
export const statusLabels: Record<string, string> = { normal: '正常', error: '异常', quota_paused: '额度暂停', quota_exhausted: '额度耗尽', rate_limited: '限流' }
export const status = (a: Account) => !a.enabled ? '已停用' : (statusLabels[a.status] || a.status)
