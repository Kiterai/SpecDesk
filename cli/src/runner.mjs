import { spawn } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import { StateError } from './state.mjs'

const MAX_RESPONSE_BYTES = 1024 * 1024
const MAX_PAGES_PER_CYCLE = 20
const STOP_GRACE_MS = 1000
const MAX_RETRY_SECONDS = 60
const TYPES = ['implementation_started', 'review_comment_created']

export function validatePage(page, after) {
  if (
    !page ||
    typeof page.worker_id !== 'string' ||
    typeof page.development_id !== 'string' ||
    !Number.isSafeInteger(page.cursor) ||
    page.cursor < (after ?? 0) ||
    typeof page.has_more !== 'boolean' ||
    !Array.isArray(page.events) ||
    page.events.length > 100
  )
    throw new Error('イベント応答が不正です')
  let previous = after ?? -1
  for (const event of page.events) {
    if (
      !event ||
      !TYPES.includes(event.type) ||
      !Number.isSafeInteger(event.sequence) ||
      event.sequence <= previous ||
      event.sequence > page.cursor ||
      event.development_id !== page.development_id ||
      typeof event.implementation_id !== 'string'
    )
      throw new Error('イベントの順序または内容が不正です')
    if (
      event.type === 'review_comment_created' &&
      (typeof event.review_id !== 'string' || typeof event.comment_id !== 'string')
    )
      throw new Error('レビューイベントが不正です')
    previous = event.sequence
  }
  if (page.has_more && (after === undefined || page.cursor === after))
    throw new Error('進まないイベントカーソルです')
  return page
}

export async function fetchEvents(worker, after, signal) {
  const combined = AbortSignal.any([
    signal,
    AbortSignal.timeout(Math.ceil(worker.requestSeconds * 1000)),
  ])
  const url = `${worker.serverUrl}/api/worker/events${after === undefined ? '' : `?after=${after}`}`
  let response
  try {
    response = await fetch(url, {
      headers: {
        Authorization: `Bearer ${worker.apiKey}`,
        Accept: 'application/json',
      },
      redirect: 'error',
      cache: 'no-store',
      signal: combined,
    })
  } catch {
    if (signal.aborted) throw signal.reason
    throw new Error('APIに接続できません（通信・タイムアウト・リダイレクトを確認）')
  }
  if (!response.ok) {
    await response.body?.cancel()
    throw new Error(
      `API HTTP ${response.status}${response.status === 409 ? '：状態カーソルを確認してください' : ''}`,
    )
  }
  let size = 0
  const chunks = []
  for await (const chunk of response.body) {
    size += chunk.length
    if (size > MAX_RESPONSE_BYTES) throw new Error('イベント応答が大きすぎます')
    chunks.push(chunk)
  }
  let page
  try {
    page = JSON.parse(Buffer.concat(chunks).toString('utf8'))
  } catch {
    throw new Error('イベント応答がJSONではありません')
  }
  return validatePage(page, after)
}

export function executeHook(worker, event, signal) {
  const command =
    worker.handlers[
      event.type === 'implementation_started' ? 'on_implementation' : 'on_review_comment'
    ]
  if (!command) return Promise.resolve()
  signal.throwIfAborted()
  return new Promise((resolve, reject) => {
    const env = {
      ...process.env,
      SPECDESK_API_KEY: worker.apiKey,
      SPECDESK_URL: worker.serverUrl,
      SPECDESK_WORKER_NAME: worker.name,
      SPECDESK_EVENT_TYPE: event.type,
      SPECDESK_EVENT_ID: String(event.sequence),
      SPECDESK_DEVELOPMENT_ID: event.development_id,
      SPECDESK_IMPLEMENTATION_ID: event.implementation_id,
      SPECDESK_REVIEW_ID: event.review_id ?? '',
      SPECDESK_COMMENT_ID: event.comment_id ?? '',
      SPECDESK_REVIEW_DECISION:
        event.type === 'review_comment_created' &&
        ['approved', 'changes_requested'].includes(event.decision)
          ? event.decision
          : '',
    }
    // Only the locally configured command enters the shell. Server values are
    // separate environment variables and JSON on stdin, never interpolated here.
    const child = spawn(worker.shell[0], [...worker.shell.slice(1), command], {
      cwd: worker.cwd,
      env,
      detached: process.platform !== 'win32',
      stdio: ['pipe', 'inherit', 'inherit'],
      windowsHide: true,
    })
    let stopped = false,
      force
    function stop() {
      if (stopped) return
      stopped = true
      if (process.platform === 'win32' && child.pid) {
        const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], {
          stdio: 'ignore',
          windowsHide: true,
        })
        killer.on('error', () => {
          child.kill()
        })
        killer.once('exit', (code) => {
          if (code !== 0) child.kill()
        })
      } else if (child.pid) {
        try {
          process.kill(-child.pid, 'SIGTERM')
        } catch {
          child.kill()
        }
        force = setTimeout(() => {
          try {
            process.kill(-child.pid, 'SIGKILL')
          } catch {}
        }, STOP_GRACE_MS)
        force.unref()
      }
    }
    const timeout = setTimeout(stop, worker.commandSeconds * 1000)
    signal.addEventListener('abort', stop, { once: true })
    child.stdin.on('error', () => {}) // Commands need not read stdin.
    child.stdin.end(JSON.stringify(event) + '\n')
    child.once('error', () => finish(new Error('シェルコマンドを起動できません')))
    child.once('close', (code) =>
      finish(
        signal.aborted
          ? signal.reason
          : stopped
            ? new Error('コマンドがタイムアウトしました')
            : code === 0
              ? null
              : new Error(`コマンドが失敗しました（終了コード${code}）`),
      ),
    )
    let finished = false
    function finish(error) {
      if (finished) return
      finished = true
      clearTimeout(timeout)
      clearTimeout(force)
      if (stopped && process.platform !== 'win32' && child.pid) {
        try {
          process.kill(-child.pid, 'SIGKILL')
        } catch {}
      }
      signal.removeEventListener('abort', stop)
      if (error) reject(error)
      else resolve()
    }
  })
}

export async function pollWorker(
  worker,
  store,
  signal,
  { fetchPage = fetchEvents, runHook = executeHook, log = console.log } = {},
) {
  let cursor = store.cursor(worker)
  for (let pageNumber = 0; pageNumber < MAX_PAGES_PER_CYCLE; pageNumber++) {
    signal.throwIfAborted()
    const page = validatePage(await fetchPage(worker, cursor, signal), cursor)
    const bootstrap = cursor === undefined
    for (const event of page.events) {
      signal.throwIfAborted()
      log(`[${worker.name}] ${event.type} #${event.sequence}`)
      await runHook(worker, event, signal)
      signal.throwIfAborted()
      if (!bootstrap) await store.checkpoint(worker, event.sequence)
    }
    await store.checkpoint(worker, page.cursor)
    cursor = page.cursor
    if (!page.has_more) return
  }
}

export async function runDaemon(
  workers,
  store,
  {
    once = false,
    signal = new AbortController().signal,
    log = console.log,
    error = console.error,
    ...dependencies
  } = {},
) {
  const controller = new AbortController()
  const combined = AbortSignal.any([signal, controller.signal])
  let failed = false
  async function loop(worker) {
    let failures = 0
    do {
      try {
        await pollWorker(worker, store, combined, { ...dependencies, log })
        failures = 0
      } catch (problem) {
        if (combined.aborted) return
        if (problem instanceof StateError) throw problem
        failed = true
        failures++
        error(`[${worker.name}] ${problem.message}`)
      }
      if (once || combined.aborted) return
      const delay = failures
        ? Math.min(MAX_RETRY_SECONDS, worker.pollSeconds * 2 ** Math.min(failures, 6))
        : worker.pollSeconds
      await sleep(delay * 1000, undefined, { signal: combined }).catch(() => {})
    } while (!combined.aborted)
  }
  const jobs = workers.map(loop)
  try {
    await Promise.all(jobs)
  } finally {
    controller.abort()
    await Promise.allSettled(jobs)
  }
  return once && failed ? 1 : 0
}
