import { describe, expect, it } from 'vitest'
import {
  encodeAttachments,
  MAX_REVIEW_BYTES,
  MAX_REVIEW_FILES,
  workflowDate,
  implementationTitle,
  workflowStatusClass,
  activeDevelopmentIds,
  unifiedDiffLines,
  reviewOutcome,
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
  it.each(['in_progress', 'open'] as const)('%s は進行中の青い状態にする', (status) => {
    expect(workflowStatusClass(status)).toBe('status-active')
  })
  it.each(['completed', 'closed'] as const)('%s は終了したグレーの状態にする', (status) => {
    expect(workflowStatusClass(status)).toBe('status-finished')
  })
})

describe('diffとレビュー結果の表示', () => {
  it('ファイル見出しを本文の追加・削除と区別する', () => {
    expect(
      unifiedDiffLines(
        '--- a\n+++ b\n@@ -1 +1 @@\n-old\n+新🙂\n context\n\\ No newline at end of file\n',
      ).map((line) => line.kind),
    ).toEqual(['hunk', 'removed', 'added', 'context', 'meta'])
    expect(unifiedDiffLines('')).toEqual([])
    expect(unifiedDiffLines('@@ -1 +1 @@\n--- 本文\n+++ 本文\n').map((line) => line.kind)).toEqual([
      'hunk',
      'removed',
      'added',
    ])
  })
  it('複数ハンク・追加・削除・改行なしの前後の行番号を計算する', () => {
    const lines = unifiedDiffLines(
      '--- a/x\n+++ b/x\n@@ -3,2 +5,2 @@\n-old\n+new\n same\n\\ No newline at end of file\n@@ -20,0 +23,1 @@\n+added\n@@ -30,1 +34,0 @@\n-deleted\n',
    )
    expect(lines.map(({ oldLine, newLine }) => [oldLine, newLine])).toEqual([
      [null, null],
      [3, null],
      [null, 5],
      [4, 6],
      [null, null],
      [null, null],
      [null, 23],
      [null, null],
      [30, null],
    ])
    expect(unifiedDiffLines('@@ -0,0 +1 @@\r\n+first\r\n')[1]).toMatchObject({
      oldLine: null,
      newLine: 1,
      text: '+first',
    })
  })
  it('オープンには結果を付けず、不明なクローズ理由を推測しない', () => {
    const base = { id: 'r', implementation_id: 'i', title: 'r', created: 1, created_by: 'u' }
    expect(reviewOutcome({ ...base, status: 'open' })).toBe('')
    expect(reviewOutcome({ ...base, status: 'closed' })).toBe('クローズ')
    expect(
      reviewOutcome({
        ...base,
        status: 'closed',
        decision: 'approved',
        close_reason: 'implementation_completed',
      }),
    ).toBe('承認')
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
