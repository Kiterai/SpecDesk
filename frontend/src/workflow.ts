import { encodeBytes } from './collaboration-model'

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
