import { ref } from 'vue'
export interface User {
  id: string
  name: string
  account_id: string
  email?: string
  admin?: boolean
}
export const MAX_ACCOUNT_ID_LENGTH = 64
export const ACCOUNT_ID_PATTERN = '[A-Za-z0-9_]+'
export interface Spec {
  id: string
  title: string
  updated: number
  applied?: number | null
}
export interface Development {
  provisional_specs: Spec[]
  id: string
  name: string
  updated: number
  project_id: string
  specs: Spec[]
  implementations: ImplementationSummary[]
  reviews: ReviewSummary[]
  workers: Worker[]
}
export interface Project {
  id: string
  name: string
  specs: Spec[]
  developments: Development[]
  members: ProjectMember[]
  can_manage_members: boolean
  implementations: ImplementationSummary[]
  reviews: ReviewSummary[]
}
export interface ProjectMember {
  id: string
  name: string
  account_id: string
  manager: boolean
}
export interface ImplementationSummary {
  id: string
  development_id: string
  development_name: string
  status: 'in_progress' | 'completed'
  started: number
  completed: number | null
  started_by: string
  completed_by: string | null
}
export interface ReviewSummary {
  id: string
  implementation_id: string
  development_name?: string
  title: string
  status: 'open' | 'closed'
  created: number
  created_by: string
  project_id?: string
  project_name?: string
  decision?: 'approved' | 'changes_requested' | null
  close_reason?: 'implementation_completed' | null
}

export interface ImplementationDiffResult {
  implementation_id: string
  previous_implementation_id: string | null
  started: number
  previous_started: number | null
  initial: boolean
  specs: {
    provisional?: boolean
    spec_id: string
    change: 'added' | 'modified' | 'removed'
    previous: { id: string; title: string; body: string; updated: number } | null
    current: { id: string; title: string; body: string; updated: number } | null
    unified_diff: string
    diff_mode: 'line' | 'bounded_replacement'
  }[]
  assets: {
    asset_id: string
    change: 'added' | 'modified' | 'removed'
    previous: { name: string; sha256: string; url: string } | null
    current: { name: string; sha256: string; url: string } | null
  }[]
}
export interface Worker {
  id: string
  name: string
  created: number
  revoked: number | null
  permissions: WorkerPermission[]
}
export type WorkerPermission = 'review' | 'complete'
export const user = ref<User | null>(null)
export const notice = ref('')
export const PAGE_SIZE = 18
export const PRESENCE_POLL_MS = 4000
export const RECONNECT_MS = 2500
export const MAX_NAME_LENGTH = 200
export class ApiError extends Error {
  constructor(
    public status: number,
    public data: { error?: string; developments?: { id: string; name: string }[] },
  ) {
    super(data.error || '処理に失敗しました')
  }
}
export const date = (value?: number | null) =>
  value ? new Date(value).toLocaleString('ja-JP') : '未反映'
export async function api<T = any>(path: string, method = 'GET', body?: unknown): Promise<T> {
  const response = await fetch(`/api${path}`, {
    method,
    headers: body instanceof FormData ? {} : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body),
  })
  if (!response.ok) {
    const data = await response.json().catch(() => ({ error: `通信エラー (${response.status})` }))
    if (response.status === 401) {
      const wasSignedIn = !!user.value
      user.value = null
      if (wasSignedIn) window.dispatchEvent(new Event('specdesk:unauthorized'))
    }
    throw new ApiError(response.status, data)
  }
  return response.json()
}
export async function run(task: () => Promise<unknown>) {
  notice.value = ''
  try {
    await task()
  } catch (e) {
    notice.value = e instanceof Error ? e.message : '処理に失敗しました'
  }
}
export function safeRedirect(value: unknown): string {
  return typeof value === 'string' &&
    value.startsWith('/') &&
    !value.startsWith('//') &&
    !value.includes('\\') &&
    !value.startsWith('/login')
    ? value
    : '/'
}
