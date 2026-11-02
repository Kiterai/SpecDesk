#!/usr/bin/env node
import { loadConfig } from './config.mjs'
import { StateStore } from './state.mjs'
import { runDaemon } from './runner.mjs'

const HELP = `Usage: specdesk-worker [--config FILE] [--once] [--check] [--reset]
  --config FILE  JSON設定（既定: specdesk-worker.json）
  --once         各キーを1回処理して終了
  --check        設定の検査だけを行う（通信・コマンド実行なし）
  --reset        保存した処理位置を初期化（進行中の実装を再実行し得る）
  --help         この説明を表示
停止: Ctrl+C。異常終了時はPIDの停止を確認して状態ファイルの.lockを削除。`

let store
const controller = new AbortController()
const stop = () => controller.abort(new Error('停止しました'))
process.once('SIGINT', stop)
process.once('SIGTERM', stop)
try {
  let filename = 'specdesk-worker.json',
    once = false,
    check = false,
    reset = false,
    help = false
  const args = process.argv.slice(2)
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--config') {
      if (!args[i + 1]) throw new Error('--configにはファイル名が必要です')
      filename = args[++i]
    } else if (args[i] === '--once') once = true
    else if (args[i] === '--check') check = true
    else if (args[i] === '--reset') reset = true
    else if (args[i] === '--help' || args[i] === '-h') help = true
    else throw new Error('不明な引数です。--helpを確認してください')
  }
  if (help) console.log(HELP)
  else {
    const config = await loadConfig(filename)
    if (check) console.log(`設定は有効です（${config.workers.length}キー）`)
    else {
      store = await new StateStore(config.stateFile).open({ reset })
      process.exitCode = await runDaemon(config.workers, store, {
        once,
        signal: controller.signal,
      })
    }
  }
} catch (problem) {
  if (!controller.signal.aborted) {
    // Do not echo config values, commands, server bodies, or API keys.
    console.error(problem.message)
    process.exitCode = 1
  }
} finally {
  if (store) await store.close()
  process.removeListener('SIGINT', stop)
  process.removeListener('SIGTERM', stop)
}
