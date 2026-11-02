import type { LoroText } from 'loro-crdt/browser'

export const AUTHORSHIP_HOVER_MS = 800
export const CURSOR_SEND_MS = 100
export const CURSOR_HEARTBEAT_MS = 10_000

export interface AuthorshipRecord {
  peer: string
  start: number
  end: number
  user_id: string
  user_name: string
  written_at: number
  unit_id: string | null
}
export interface RemoteCursor {
  client_id: string
  user_id: string
  user_name: string
  anchor: string
  head: string
  updated: number
}
export interface HistoryPatch {
  line: number
  column: number
  line_key: string
  removed: string
  inserted: string
  started: number
  updated: number
}
export function encodeBytes(bytes: Uint8Array): string {
  let result = ''
  for (const byte of bytes) result += String.fromCharCode(byte)
  return btoa(result)
}
export const decodeBytes = (encoded: string) =>
  Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0))

export class AuthorshipIndex {
  version = 0
  private records = new Map<string, Map<number, AuthorshipRecord>>()
  private sorted = new Map<string, AuthorshipRecord[]>()
  merge(records: AuthorshipRecord[], full = false) {
    if (full || records.length) this.version++
    if (full) {
      this.records.clear()
      this.sorted.clear()
    }
    const touched = new Set<string>()
    for (const record of records) {
      let peer = this.records.get(record.peer)
      if (!peer) {
        peer = new Map()
        this.records.set(record.peer, peer)
      }
      peer.set(record.start, record)
      touched.add(record.peer)
    }
    for (const peer of touched)
      this.sorted.set(
        peer,
        [...this.records.get(peer)!.values()].sort((a, b) => a.start - b.start),
      )
  }
  get(id: { peer: string; counter: number }): AuthorshipRecord | undefined {
    const records = this.sorted.get(id.peer)
    if (!records) return undefined
    let low = 0,
      high = records.length
    while (low < high) {
      const mid = (low + high) >>> 1
      if (records[mid]!.start <= id.counter) low = mid + 1
      else high = mid
    }
    const record = records[low - 1]
    return record && id.counter < record.end ? record : undefined
  }
}

export function authorshipAt(
  text: Pick<LoroText, 'getCursor'>,
  index: AuthorshipIndex,
  position: number,
): AuthorshipRecord | undefined {
  let cursor: ReturnType<LoroText['getCursor']>
  try {
    cursor = text.getCursor(position, 0)
    const id = cursor?.pos()
    return id ? index.get(id) : undefined
  } catch {
    return undefined
  } finally {
    cursor?.free()
  }
}
export const authorshipSignature = (record?: AuthorshipRecord) =>
  record ? record.user_id : 'unknown'
export function collaborationColor(key: string, pastel = false): string {
  const HUE_STEP = 137
  let hash = 0
  for (const c of key) hash = (hash * 31 + c.charCodeAt(0)) | 0
  return `hsl(${Math.abs(hash * HUE_STEP) % 360} ${pastel ? '65% 78%' : '65% 38%'})`
}

export interface AuthorshipRun {
  from: number
  to: number
  line: number
  signature: string
}

export function hoverCharacterPosition(value: string, position: number): number | undefined {
  if (!value.length) return undefined
  let pos = Math.max(0, Math.min(position, value.length - 1))
  if (value[pos] === '\n') {
    let before = pos - 1,
      after = pos + 1
    while (before >= 0 || after < value.length) {
      if (before >= 0 && value[before] !== '\n') {
        pos = before
        break
      }
      if (after < value.length && value[after] !== '\n') {
        pos = after
        break
      }
      before--
      after++
    }
    if (value[pos] === '\n') return undefined
  }
  const code = value.charCodeAt(pos)
  return code >= 0xdc00 && code <= 0xdfff ? pos - 1 : pos
}
export function mixedAuthorshipRuns(runs: AuthorshipRun[]): AuthorshipRun[] {
  const lines = new Map<number, Set<string>>()
  for (const run of runs) {
    const keys = lines.get(run.line) || new Set()
    keys.add(run.signature)
    lines.set(run.line, keys)
  }
  return runs.filter((run) => (lines.get(run.line)?.size || 0) > 1)
}
