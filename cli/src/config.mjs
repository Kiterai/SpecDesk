import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { createHash } from 'node:crypto'

export const DEFAULT_POLL_SECONDS = 5
export const DEFAULT_REQUEST_SECONDS = 30
export const DEFAULT_COMMAND_SECONDS = 3600
export const MAX_WORKERS = 32
const MAX_CONFIG_BYTES = 1024 * 1024
const DEFAULT_SHELL =
  process.platform === 'win32'
    ? ['powershell.exe', '-NoProfile', '-NonInteractive', '-Command']
    : ['/bin/sh', '-c']

function object(value, keys, where) {
  if (
    !value ||
    Array.isArray(value) ||
    typeof value !== 'object' ||
    Object.keys(value).some((key) => !keys.includes(key))
  ) {
    throw new Error(`${where}: 設定項目が不正です`)
  }
}
function string(value, label) {
  if (typeof value !== 'string' || !value.trim() || value.includes('\0'))
    throw new Error(`${label}: 空でない文字列が必要です`)
  return value
}
function seconds(value, fallback, max, label) {
  value ??= fallback
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0.1 || value > max)
    throw new Error(`${label}: 秒数が不正です`)
  return value
}

export function parseConfig(raw, filename, env = process.env) {
  object(
    raw,
    ['workers', 'state_file', 'poll_interval_seconds', 'request_timeout_seconds'],
    'config',
  )
  if (!Array.isArray(raw.workers) || raw.workers.length < 1 || raw.workers.length > MAX_WORKERS)
    throw new Error(`workersは1〜${MAX_WORKERS}件必要です`)
  const base = dirname(resolve(filename))
  const poll = seconds(
    raw.poll_interval_seconds,
    DEFAULT_POLL_SECONDS,
    3600,
    'poll_interval_seconds',
  )
  const requestTimeout = seconds(
    raw.request_timeout_seconds,
    DEFAULT_REQUEST_SECONDS,
    300,
    'request_timeout_seconds',
  )
  const names = new Set()
  const workers = raw.workers.map((w) => {
    object(
      w,
      [
        'name',
        'server_url',
        'api_key',
        'api_key_env',
        'cwd',
        'shell',
        'on_implementation',
        'on_review_comment',
        'poll_interval_seconds',
        'command_timeout_seconds',
        'allow_insecure_http',
      ],
      'worker',
    )
    const name = string(w.name, 'name')
    if (!/^[A-Za-z0-9_-]+$/.test(name) || names.has(name))
      throw new Error('ワーカー名は英数字・_・-で一意に指定してください')
    names.add(name)
    const url = new URL(string(w.server_url, `${name}.server_url`))
    if (
      !['http:', 'https:'].includes(url.protocol) ||
      url.username ||
      url.password ||
      url.search ||
      url.hash
    )
      throw new Error(`${name}: server_urlが不正です`)
    if (w.allow_insecure_http !== undefined && typeof w.allow_insecure_http !== 'boolean')
      throw new Error(`${name}: allow_insecure_httpは真偽値です`)
    if (
      url.protocol !== 'https:' &&
      !['localhost', '127.0.0.1', '[::1]'].includes(url.hostname) &&
      w.allow_insecure_http !== true
    )
      throw new Error(`${name}: HTTPSを使用してください。平文通信は明示的な許可が必要です`)
    if ((w.api_key !== undefined) === (w.api_key_env !== undefined))
      throw new Error(`${name}: api_keyまたはapi_key_envの片方だけを指定してください`)
    const apiKey = string(
      w.api_key_env !== undefined ? env[string(w.api_key_env, 'api_key_env')] : w.api_key,
      `${name}.APIキー`,
    )
    if (apiKey.length > 256 || /\s/.test(apiKey)) throw new Error(`${name}: APIキーが不正です`)
    const shell = w.shell ?? DEFAULT_SHELL
    if (
      !Array.isArray(shell) ||
      !shell.length ||
      shell.some((part) => typeof part !== 'string' || part.includes('\0')) ||
      !shell[0]
    )
      throw new Error(`${name}: shellは実行ファイルと引数の配列です`)
    const handlers = {}
    for (const key of ['on_implementation', 'on_review_comment']) {
      if (w[key] !== undefined) handlers[key] = string(w[key], `${name}.${key}`)
    }
    if (!Object.keys(handlers).length) throw new Error(`${name}: 少なくとも1つのコマンドが必要です`)
    const serverUrl = url.href.replace(/\/+$/, '')
    return {
      name,
      serverUrl,
      apiKey,
      shell: [...shell],
      handlers,
      cwd: resolve(base, w.cwd === undefined ? '.' : string(w.cwd, `${name}.cwd`)),
      pollSeconds: seconds(w.poll_interval_seconds, poll, 3600, `${name}.poll_interval_seconds`),
      commandSeconds: seconds(
        w.command_timeout_seconds,
        DEFAULT_COMMAND_SECONDS,
        7 * 86400,
        `${name}.command_timeout_seconds`,
      ),
      requestSeconds: requestTimeout,
      source: createHash('sha256').update(`${serverUrl}\0${apiKey}`).digest('hex'),
    }
  })
  const stateFile = resolve(
    base,
    raw.state_file === undefined
      ? '.specdesk-worker-state.json'
      : string(raw.state_file, 'state_file'),
  )
  const normalized = (value) => (process.platform === 'win32' ? value.toLowerCase() : value)
  if (normalized(stateFile) === normalized(resolve(filename)))
    throw new Error('設定ファイルを状態保存先には指定できません')
  return { workers, stateFile }
}

export async function loadConfig(filename, env) {
  const bytes = await readFile(filename)
  if (bytes.length > MAX_CONFIG_BYTES) throw new Error('設定ファイルが大きすぎます')
  let value
  try {
    value = JSON.parse(bytes.toString('utf8'))
  } catch {
    throw new Error('設定ファイルは正しいJSONで指定してください')
  }
  return parseConfig(value, filename, env)
}
