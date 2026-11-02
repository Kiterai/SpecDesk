import { describe, expect, it } from 'vitest'
import { encodeAttachments, MAX_REVIEW_BYTES, MAX_REVIEW_FILES } from './workflow'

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
