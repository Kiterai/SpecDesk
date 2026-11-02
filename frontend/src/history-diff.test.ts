import { describe, expect, it } from 'vitest'
import { historyDiffLines, numberedHistoryDiff } from './history-diff'

describe('編集履歴diffの行番号', () => {
  it('旧形式の履歴は全文の変更前・変更後で行番号を進める', () => {
    expect(
      numberedHistoryDiff('共通\n旧\n末尾', '共通\n新\n追加\n末尾').map(({ oldLine, newLine }) => [
        oldLine,
        newLine,
      ]),
    ).toEqual([
      [1, 1],
      [2, null],
      [null, 2],
      [null, 3],
      [3, 4],
    ])
    expect(historyDiffLines({ previous_body: '', body: '最初\n' })[0]).toMatchObject({
      oldLine: null,
      newLine: 1,
    })
  })
  it('断片の開始行を使い、他人の編集を含む全文比較はしない', () => {
    const revision = {
      previous_body: '他者の前',
      body: '他者の後',
      patches: [
        {
          line: 5,
          column: 3,
          line_key: 'a',
          removed: '旧🙂\n次\n',
          inserted: '新🙂\n',
          started: 1,
          updated: 2,
        },
        {
          line: 20,
          column: 0,
          line_key: 'b',
          removed: '',
          inserted: '追加\n',
          started: 3,
          updated: 4,
        },
      ],
    }
    const lines = historyDiffLines(revision)
    expect(lines.map(({ oldLine, newLine }) => [oldLine, newLine])).toEqual([
      [5, null],
      [6, null],
      [null, 5],
      [null, 20],
    ])
    expect(lines.some((line) => line.text.includes('他者'))).toBe(false)
    expect(historyDiffLines({ ...revision, patches: [] })).toEqual([])
  })
  it('空行と末尾改行の有無でも架空の行を増やさない', () => {
    expect(numberedHistoryDiff('', '\n\n').map((line) => line.newLine)).toEqual([1, 2])
    expect(numberedHistoryDiff('最後', '').map((line) => line.oldLine)).toEqual([1])
    expect(numberedHistoryDiff('同じ\r\n', '同じ\r\n')).toEqual([
      { text: '同じ', kind: 'context', oldLine: 1, newLine: 1 },
    ])
  })
})
