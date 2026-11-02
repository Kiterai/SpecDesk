import { describe, expect, it } from 'vitest'
import {
  encodeAttachments,
  MAX_REVIEW_BYTES,
  MAX_REVIEW_FILES,
  workflowDate,
  implementationTitle,
  workflowStatusClass,
  activeDevelopmentIds,
} from './workflow'

describe('レビュー添付ファイル', () => {
  it('日本語ファイル名と内容をBase64で送信する', async () => {
    const files = await encodeAttachments([new File(['添付🙂'], '資料.txt')])
    expect(files[0]?.name).toBe('資料.txt')
    expect(
      new TextDecoder().decode(Uint8Array.from(atob(files[0]!.data), (c) => c.charCodeAt(0))),
    ).toBe('添付🙂')
  })
  it('ファイルなしも送信できる', async () => expect(await encodeAttachments([])).toEqual([]))
  it('件数制限を超えるファイルを拒否する', async () => {
    await expect(
      encodeAttachments(Array.from({ length: MAX_REVIEW_FILES + 1 }, () => new File([], 'x'))),
    ).rejects.toThrow('10件')
  })
  it('合計サイズの制限を超えるファイルを拒否する', async () => {
    await expect(
      encodeAttachments([new File([new Uint8Array(MAX_REVIEW_BYTES)], 'a'), new File(['x'], 'b')]),
    ).rejects.toThrow('5MiB')
  })
})

describe('実装の発行日時', () => {
  it('ローカル日時を秒なし・ゼロ埋めで表示する', () => {
    expect(workflowDate(new Date(2026, 0, 2, 3, 4, 59).getTime())).toBe('2026/01/02 03:04')
  })
  it('実装の見出しを開発名(発行日時)にする', () => {
    expect(implementationTitle('hoge', new Date(2026, 9, 24, 12, 34).getTime())).toBe(
      'hoge(2026/10/24 12:34)',
    )
  })
})

describe('状態ラベルの配色', () => {
  it.each(['in_progress', 'open'] as const)('%s は緑の状態にする', (status) => {
    expect(workflowStatusClass(status)).toBe('status-active')
  })
  it.each(['completed', 'closed'] as const)('%s は紫の状態にする', (status) => {
    expect(workflowStatusClass(status)).toBe('status-finished')
  })
})

describe('進行中の実装がある開発', () => {
  it('進行中のみを抽出し、完了済み・重複を除く', () => {
    expect([
      ...activeDevelopmentIds([
        { development_id: 'active', status: 'in_progress' },
        { development_id: 'completed', status: 'completed' },
        { development_id: 'active', status: 'completed' },
        { development_id: 'active', status: 'in_progress' },
      ]),
    ]).toEqual(['active'])
  })
  it('進行中の実装がなければ開発を強調しない', () => {
    expect(activeDevelopmentIds([]).size).toBe(0)
  })
})
