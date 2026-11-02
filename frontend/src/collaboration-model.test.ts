import { describe, expect, it } from 'vitest'
import { Cursor, LoroDoc } from 'loro-crdt'
import {
  AUTHORSHIP_HOVER_MS,
  AuthorshipIndex,
  authorshipAt,
  authorshipSignature,
  decodeBytes,
  encodeBytes,
  mixedAuthorshipRuns,
  type AuthorshipRecord,
} from './collaboration-model'

const record = (
  peer: string,
  start: number,
  end: number,
  user = 'alice',
  written = 1000,
): AuthorshipRecord => ({
  peer,
  start,
  end,
  user_id: user,
  user_name: user,
  written_at: written,
  unit_id: 'unit',
})

describe('文字IDによる作者の追跡', () => {
  it('同じ文字が連続していても、指定位置の挿入だけを別ユーザの文字にする', () => {
    const a = new LoroDoc()
    a.setPeerId('42')
    a.getText('content').insert(0, 'aaaa')
    a.commit()
    const b = new LoroDoc()
    b.import(a.export({ mode: 'snapshot' }))
    b.setPeerId('84')
    b.getText('content').splice(1, 0, 'a')
    b.commit()
    const authors = new AuthorshipIndex()
    authors.merge([record('42', 0, 4), record('84', 0, 1, 'bob')])
    expect(
      [0, 1, 2, 3, 4].map((pos) => authorshipAt(b.getText('content'), authors, pos)?.user_id),
    ).toEqual(['alice', 'bob', 'alice', 'alice', 'alice'])
    a.free()
    b.free()
  })
  it('範囲の拡張・重複受信を処理し、以前の文字の日時は変えない', () => {
    const authors = new AuthorshipIndex()
    authors.merge([record('1', 0, 1)])
    authors.merge([record('1', 0, 2)])
    authors.merge([record('1', 2, 3, 'bob', 2000)])
    expect(authors.get({ peer: '1', counter: 1 })?.user_id).toBe('alice')
    expect(authors.get({ peer: '1', counter: 0 })?.written_at).toBe(1000)
    expect(authors.get({ peer: '1', counter: 2 })?.user_id).toBe('bob')
    expect(authors.get({ peer: '1', counter: 3 })).toBeUndefined()
  })
  it('日本語と絵文字をUTF-16位置から正しい文字IDに対応させる', () => {
    const doc = new LoroDoc()
    doc.setPeerId('42')
    const text = doc.getText('content')
    text.insert(0, 'あ🙂B')
    doc.commit()
    const authors = new AuthorshipIndex()
    authors.merge([record('42', 0, 2), record('42', 2, 3, 'bob', 2000)])
    expect(authorshipAt(text, authors, 0)?.user_id).toBe('alice')
    expect(authorshipAt(text, authors, 1)?.user_id).toBe('alice')
    expect(authorshipAt(text, authors, 3)?.user_id).toBe('bob')
    doc.free()
  })
  it('同時挿入と再配置の後も別ユーザの文字を取り違えない', () => {
    const a = new LoroDoc()
    a.setPeerId('42')
    a.getText('content').insert(0, 'base')
    a.commit()
    const b = new LoroDoc()
    b.import(a.export({ mode: 'snapshot' }))
    b.setPeerId('84')
    a.getText('content').insert(1, 'X')
    a.commit()
    b.getText('content').insert(1, 'Y')
    b.commit()
    a.import(b.export({ mode: 'snapshot' }))
    const authors = new AuthorshipIndex()
    authors.merge([record('42', 0, 5), record('84', 0, 1, 'bob', 2000)])
    let position = 0
    for (const char of a.getText('content').toString()) {
      expect(authorshipAt(a.getText('content'), authors, position)?.user_id).toBe(
        char === 'Y' ? 'bob' : 'alice',
      )
      position += char.length
    }
    a.free()
    b.free()
  })
  it('記録のない既存文字の作者を推測しない', () => {
    const doc = new LoroDoc()
    doc.getText('content').insert(0, '旧本文')
    doc.commit()
    expect(authorshipAt(doc.getText('content'), new AuthorshipIndex(), 0)).toBeUndefined()
    doc.free()
  })
})

describe('相対カーソルと表示境界', () => {
  it('送受信したカーソルが、他の文字の挿入後も同じ文字を指す', () => {
    const doc = new LoroDoc()
    const text = doc.getText('content')
    text.insert(0, 'あ🙂B')
    doc.commit()
    const original = text.getCursor(1, 0)!
    const encoded = encodeBytes(original.encode())
    original.free()
    text.insert(0, 'X')
    doc.commit()
    const restored = Cursor.decode(decodeBytes(encoded))
    const position = doc.getCursorPos(restored)
    expect(position?.offset).toBe(2)
    position?.update?.free()
    restored.free()
    doc.free()
  })
  it('同一行の作者が異なる場合だけ区切り、同じ作者の時刻の違いはまとめる', () => {
    const alice = authorshipSignature(record('1', 0, 1))
    const bob = authorshipSignature(record('2', 0, 1, 'bob'))
    const runs = [
      { from: 0, to: 1, line: 1, signature: alice },
      { from: 1, to: 2, line: 1, signature: bob },
      { from: 3, to: 4, line: 2, signature: alice },
    ]
    expect(mixedAuthorshipRuns(runs)).toHaveLength(2)
    expect(authorshipSignature(record('1', 0, 1, 'alice', 2000))).toBe(alice)
    expect(
      mixedAuthorshipRuns([
        { from: 0, to: 1, line: 1, signature: alice },
        {
          from: 1,
          to: 2,
          line: 1,
          signature: authorshipSignature(record('1', 1, 2, 'alice', 2000)),
        },
      ]),
    ).toEqual([])
  })
  it('ホバーの待機時間は0.8秒にする', () => expect(AUTHORSHIP_HOVER_MS).toBe(800))
})
