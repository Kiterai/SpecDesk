import { ref } from 'vue'
export interface User {
  id: string
  name: string
  email: string
  admin: boolean
}
export interface Spec {
  id: string
  title: string
  updated: number
  applied?: number | null
}
export interface Development {
  id: string
  name: string
  updated: number
  project_id: string
  specs: Spec[]
}
export interface Project {
  id: string
  name: string
  specs: Spec[]
  developments: Development[]
  members: User[]
}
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
