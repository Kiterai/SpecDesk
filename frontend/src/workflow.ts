import { encodeBytes } from './collaboration-model'
import type { ImplementationSummary, ReviewSummary } from './api'

export function reviewOutcome(review: ReviewSummary): string {
  if (review.status !== 'closed') return ''
  if (review.decision === 'approved') return '承認'
  if (review.decision === 'changes_requested') return '差し戻し'
  return review.close_reason === 'implementation_completed' ? '実装完了によりクローズ' : 'クローズ'
}

export function unifiedDiffLines(diff: string) {
  if (!diff) return []
  const lines = diff.split('\n')
  if (lines.at(-1) === '') lines.pop()
  let inHunk = false
  return lines.map((text) => {
    if (text.startsWith('@@')) inHunk = true
    return {
      text: text.replace(/\r$/, ''),
      kind:
        !inHunk && (text.startsWith('--- ') || text.startsWith('+++ '))
          ? 'header'
          : text.startsWith('@@')
            ? 'hunk'
            : text.startsWith('+')
              ? 'added'
              : text.startsWith('-')
                ? 'removed'
                : text.startsWith('\\')
                  ? 'meta'
                  : 'context',
    }
  })
}

export const activeDevelopmentIds = (
  implementations: Pick<ImplementationSummary, 'development_id' | 'status'>[],
) =>
  new Set(
    implementations
      .filter((item) => item.status === 'in_progress')
      .map((item) => item.development_id),
  )

export const workflowStatusClass = (status: 'in_progress' | 'completed' | 'open' | 'closed') =>
  status === 'in_progress' || status === 'open' ? 'status-active' : 'status-finished'

export function workflowDate(timestamp: number): string {
  const value = new Date(timestamp)
  const pad = (part: number) => String(part).padStart(2, '0')
  return `${value.getFullYear()}/${pad(value.getMonth() + 1)}/${pad(value.getDate())} ${pad(value.getHours())}:${pad(value.getMinutes())}`
}
export const implementationTitle = (name: string, started: number) =>
  `${name}(${workflowDate(started)})`

export const MAX_REVIEW_FILES = 10
export const MAX_REVIEW_BYTES = 5 * 1024 * 1024
export async function encodeAttachments(files: File[]) {
  if (files.length > MAX_REVIEW_FILES) throw new Error('添付ファイルは10件までです')
  if (files.reduce((total, file) => total + file.size, 0) > MAX_REVIEW_BYTES)
    throw new Error('添付ファイルの合計は5MiB以下にしてください')
  return Promise.all(
    files.map(async (file) => ({
      name: file.name,
      data: encodeBytes(new Uint8Array(await file.arrayBuffer())),
    })),
  )
}
