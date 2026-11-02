import { mkdir, open, readFile, rename, unlink } from 'node:fs/promises'
import { dirname } from 'node:path'
import { randomUUID } from 'node:crypto'
import { hostname } from 'node:os'

export class StateError extends Error {}

export class StateStore {
  constructor(filename) {
    this.filename = filename
    this.lockFile = `${filename}.lock`
    this.data = { version: 1, workers: Object.create(null) }
    this.queue = Promise.resolve()
  }
  async open({ reset = false } = {}) {
    await mkdir(dirname(this.filename), { recursive: true, mode: 0o700 })
    try {
      this.lock = await open(this.lockFile, 'wx', 0o600)
    } catch {
      throw new StateError(
        '状態ファイルは別のCLIによりロックされています。異常終了後は停止を確認して.lockを削除してください',
      )
    }
    try {
      await this.lock.writeFile(JSON.stringify({ pid: process.pid, host: hostname() }))
      let raw
      try {
        raw = await readFile(this.filename)
      } catch (error) {
        if (error.code !== 'ENOENT') throw error
      }
      if (raw && !reset) {
        if (raw.length > 10 * 1024 * 1024) throw new StateError('状態ファイルが大きすぎます')
        const data = JSON.parse(raw)
        if (
          data.version !== 1 ||
          !data.workers ||
          Array.isArray(data.workers) ||
          typeof data.workers !== 'object'
        )
          throw new StateError('状態ファイルが不正です')
        for (const entry of Object.values(data.workers)) {
          if (
            !entry ||
            !/^[a-f0-9]{64}$/.test(entry.source) ||
            !Number.isSafeInteger(entry.cursor) ||
            entry.cursor < 0
          )
            throw new StateError('状態ファイルのカーソルが不正です')
        }
        this.data.workers = Object.assign(Object.create(null), data.workers)
      }
      if (reset) await this.write()
    } catch {
      await this.close()
      throw new StateError(
        '状態ファイルを読み込めません。保存内容を確認してください（--resetで再初期化）',
      )
    }
    return this
  }
  cursor(worker) {
    const entry = this.data.workers[worker.name]
    return entry?.source === worker.source ? entry.cursor : undefined
  }
  checkpoint(worker, cursor) {
    const operation = this.queue.then(async () => {
      const previous = this.data.workers[worker.name]
      if (previous?.source === worker.source && previous.cursor === cursor) return
      this.data.workers[worker.name] = { source: worker.source, cursor }
      try {
        await this.write()
      } catch {
        throw new StateError('処理位置を保存できません。重複実行を避けるため停止します')
      }
    })
    this.queue = operation.catch(() => {})
    return operation
  }
  async write() {
    const temporary = `${this.filename}.${randomUUID()}.tmp`
    try {
      const file = await open(temporary, 'wx', 0o600)
      try {
        await file.writeFile(JSON.stringify(this.data, null, 2) + '\n')
        await file.sync()
      } finally {
        await file.close()
      }
      await rename(temporary, this.filename)
    } finally {
      await unlink(temporary).catch(() => {})
    }
  }
  async close() {
    await this.queue
    if (this.lock) {
      await this.lock.close()
      this.lock = undefined
      await unlink(this.lockFile).catch(() => {})
    }
  }
}
