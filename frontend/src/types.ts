export interface Filter { plan: string; plans: string[]; status: string; group: string; groups: string[]; keyword: string }
export type TriggerCode = number | string
export type AudioSignal = 'too_short' | 'accepted' | 'unsupported' | 'not_detected'
export type DetectionMethod = 'fingerprint' | 'audio' | 'top_p'
export const detectionMethodLabels: Record<DetectionMethod, string> = {
  fingerprint: '指纹检测', audio: '音频检测', top_p: 'top_p 检测'
}
export const detectionMethodsOf = (config: DetectionConfig | null | undefined): DetectionMethod[] =>
  config?.detectionMethods?.length ? config.detectionMethods : [config?.detectionMethod ?? 'fingerprint']
export const usesDetectionMethod = (config: DetectionConfig, method: DetectionMethod) =>
  detectionMethodsOf(config).includes(method) || config.confirmationMethod === method
export interface WsTrigger { enabled: boolean; model: string; topP: number; consecutive: number }
export interface PassiveRule {
  model: string;
  safety: 'auto' | 'disabled' | 'missing' | 'disabled_or_missing' | 'off';
  httpTopP: number | null;
  wsTopP: number | null;
}
export interface PassiveAccount {
  accountId: string; requestId: string; model: string; at: number; reason: string
  matched: boolean | null; inScope: boolean
  signals: { websocket: boolean; safety: boolean | null; trustedHttp: boolean; topP: number | null; explicit: boolean; responseModel?: string; fasterModel?: string }
}
export interface PassiveStatus { accounts: PassiveAccount[]; dropped: number; scopePending?: boolean }
export interface Config {
  triggerWs?: WsTrigger; triggerPaused?: boolean;
  passive?: { enabled: boolean; plans: string[]; groups: string[]; rules: PassiveRule[] };
  requestModel: string; keyId: string; temperature: number | null; reasoningEffort: string; maxOutputTokens: number; timeoutSeconds: number;
  degradedModels: string[]; detectionMethod: DetectionMethod; detectionMethods?: DetectionMethod[]; confirmationMethod?: DetectionMethod | null; degradeRule: 'degraded_model' | 'target_mismatch'; normalGroupId: string; normalGroupIds?: string[]; aliases: Record<string, string>; lowConfidencePercent: number; degradedPercent: number; confirmationRounds: number;
  triggerErrorCodes: TriggerCode[]; triggerCooldownMinutes: number; triggerPlans: string[]; triggerGroups: string[]; triggerPendingGroupId: string; triggerAutoRestore: boolean;
  lowConfidenceRetries: number; failureRetries: number; requestRejectedAction: 'continue' | 'disable'; retryDelaySeconds: number; autoDisable: boolean; autoMoveGroup: boolean; targetGroupId: string; retentionDays: number; retentionPerAccount: number;
  schedules?: SchedulePlan[]; skipDetectConfirm?: boolean;
  schedule: { enabled: boolean; kind: string; intervalMinutes: number; time: string; timezone: string; scope: string; accountIds: string[]; filter: Filter };
  autoCheckUpdates: boolean; updateIntervalHours: number; mirrorPrefix: string; maxConcurrency: number; challengesPerRound: number;
}
export const detectionFields = [
  'requestModel','keyId','temperature','reasoningEffort','maxOutputTokens','timeoutSeconds',
  'degradedModels','detectionMethod','detectionMethods','confirmationMethod','degradeRule','normalGroupId','normalGroupIds','aliases','lowConfidencePercent',
  'degradedPercent','confirmationRounds','lowConfidenceRetries','failureRetries','requestRejectedAction',
  'retryDelaySeconds','autoDisable','autoMoveGroup','targetGroupId','maxConcurrency','challengesPerRound'
] as const
export type DetectionConfig = Pick<Config, typeof detectionFields[number]>
export interface SchedulePlan {
  id: string; name: string; priority: number; schedule: Config['schedule']; detection: DetectionConfig; autoRestore: boolean
}
export interface ScheduleState {
  nextDue: number | null; lastRunAt: number | null; error: string | null
  matched: number; submitted: number; busy: number; overlap: number
}
export type ScheduleStates = Record<string, ScheduleState>
export interface Group { id: string; name: string }
export interface Account { id: string; name: string; email: string | null; provider: string; enabled: boolean; status: string; planType: string | null; groups: { id: string; name: string }[]; supported: boolean }
export interface Model { id: string; label: string; family: string }
export interface Bank { chunks?: number; rawBytes?: number; storedBytes?: number; hash: string; commit: string; builtAt: string; models: Model[]; calibrated?: boolean }
export interface Banks { capacityBytes?: number; active: Bank; previous: Bank | null; builtin: Bank; engineCommit: string; update: { checkedAt: number | null; lastAttemptAt: number | null; error: string | null; available: Bank | null; added: string[]; removed: string[] } }
export interface Progress { stage: string; stageStartedAt: number; updatedAt: number; detail: { nextAt?: number; receivedBytes?: number; outputBytes?: number; reasoningBytes?: number; requestId?: string; round?: number; attempt?: number; challenge?: number; challengeCount?: number; expectedCount?: number } }
export interface ProbeFailure { classification: string | null; code: string | null; retryAfterMs: number | null; httpStatus: number | null }
export interface Job { plan?: {id:string;name:string}; detectionMethod?: DetectionMethod; detectionMethods?: DetectionMethod[]; failure?: ProbeFailure | null; progress?: Progress; nextAt?: number; roundAttempts?: number; attemptLimit?: number; attemptCount: number; id: string; accountId: string; accountName: string; source: string; status: string; verdict: string; message: string; createdAt: number; finishedAt: number | null; roundCount: number; sampleCount: number; consecutive: number; prediction: string | null; probability: number | null; bankHash: string | null; disableState: string; groupState: string; triggerGroupVerified?: boolean; triggerCode?: TriggerCode | null }
export interface TriggerSource { code: TriggerCode; requestId: string | null; message: string | null; observedAt: number }
export interface ErrorTrigger { passive?: boolean; ws?: WsTrigger; wsObservedAt?: number | null; enabled: boolean; codes: TriggerCode[]; since: number | null; checkedAt: number | null; error: string | null; matchedAt: number | null; matchedAccount: string | null; matchedCode: TriggerCode | null; matchedTotal: number }
export interface MethodResult { method: DetectionMethod; verdict: string; confirmation: boolean; message: string }
export interface Report { methodResults?: MethodResult[]; plan?: {id:string;name:string;autoRestore:boolean}; trigger?: TriggerSource; source?: string; createdAt?: number; finishedAt?: number | null; roundAttempts?: number; progress?: Progress; id: string; accountId: string; accountName: string; status: string; verdict: string; message: string; config: Config; bankHash: string | null; bankCommit: string | null; engineCommit: string; disableState: string; disableError: string | null; groupState: string; triggerGroupVerified?: boolean; groupError: string | null; attempts: { requestId: string | null; at: number; error: string | null; diagnostics?: { audio?: AudioSignal; method?: DetectionMethod; topP?: number; kind: string; elapsedMs: number; receivedBytes: number; outputBytes?: number; reasoningBytes?: number; partial?: boolean; budgetMs: number | null; failure?: ProbeFailure } | null }[]; rounds: { audio?: AudioSignal; method?: DetectionMethod; topP?: number; confirmation?: boolean; number: number; verdict: string; finishedAt: number; score: null | { prediction: string; probability: number | null; decision?: string; rankingScore?: number | null; usedOutputs?: number; reason?: string; results: { model: string; label: string; family: string; probability: number | null; score?: number }[]; families: { family: string; display_name: string; probability: number }[] } }[] }
export interface Bridge { version: number; theme: string; request(input: { method: string; path: string; query?: string; contentType?: string; body?: string }): Promise<{ status: number; contentType: string; body: ArrayBuffer }> }
declare global { interface Window { codexProxyPlugin?: Bridge } }
