// Run only against a disposable SpecDesk test database. No mail or external commands.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { loadConfig } from '../src/config.mjs'
import { StateStore } from '../src/state.mjs'
import { executeHook, runDaemon } from '../src/runner.mjs'

const base = process.env.SMOKE_URL || 'http://localhost:18080'
let cookie = ''
async function api(path, method = 'GET', body, key, expected = 200) {
  const response = await fetch(`${base}/api${path}`, {
    method,
    headers: {
      Origin: base,
      'Content-Type': 'application/json',
      ...(key ? { Authorization: `Bearer ${key}` } : { Cookie: cookie }),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  assert.equal(response.status, expected, path)
  if (path.startsWith('/worker/events'))
    assert.match(response.headers.get('cache-control') || '', /no-store/)
  if (response.headers.has('set-cookie')) cookie = response.headers.get('set-cookie').split(';')[0]
  return response.json()
}

await api('/login', 'POST', {
  email: process.env.SMOKE_ADMIN_EMAIL || 'admin@example.test',
  password: process.env.SMOKE_ADMIN_PASSWORD || 'Test-only-password-2026',
})
const project = await api('/projects', 'POST', {
  name: `CLI検証 ${Date.now()}`,
})
const entries = []
for (const name of ['first', 'second']) {
  const spec = await api(`/projects/${project.id}/specs`, 'POST')
  const dev = await api(`/projects/${project.id}/developments`, 'POST', {
    name,
    specs: [spec.id],
  })
  const key = await api(`/developments/${dev.id}/workers`, 'POST', {
    name,
    permissions: [],
  })
  const implementation = await api(`/developments/${dev.id}/apply`, 'POST')
  entries.push({ name, dev, key, implementation })
  const events = await api('/worker/events', 'GET', undefined, key.api_key)
  assert.equal(events.worker_id, key.id)
  assert.deepEqual(events.permissions, [])
}

await mkdir('.cache', { recursive: true })
const directory = await mkdtemp(resolve('.cache/worker-smoke-'))
const configFile = join(directory, 'config.json')
const cli = fileURLToPath(new URL('../src/cli.mjs', import.meta.url))
const command =
  "const fs=require('node:fs');const event=JSON.parse(fs.readFileSync(0,'utf8'));fs.appendFileSync('runs.jsonl',JSON.stringify({worker:process.env.SPECDESK_WORKER_NAME,decision:process.env.SPECDESK_REVIEW_DECISION,event})+'\\n')"
const config = {
  workers: entries.map((entry) => ({
    name: entry.name,
    server_url: base,
    api_key_env: `CLI_KEY_${entry.name}`,
    cwd: '.',
    shell: [process.execPath, '-e'],
    on_implementation: command,
    on_review_comment: command,
  })),
}
const env = {
  ...process.env,
  ...Object.fromEntries(entries.map((entry) => [`CLI_KEY_${entry.name}`, entry.key.api_key])),
}
async function run(expected = 0) {
  await writeFile(configFile, JSON.stringify(config))
  await new Promise((resolve, reject) => {
    const child = spawn(
      process.execPath,
      ['--use-env-proxy', cli, '--config', configFile, '--once'],
      { env, stdio: ['ignore', 'pipe', 'pipe'] },
    )
    let output = ''
    child.stdout.on('data', (data) => {
      output += data
    })
    child.stderr.on('data', (data) => {
      output += data
    })
    const timer = setTimeout(() => {
      child.kill()
      reject(new Error('CLI test timeout'))
    }, 20000)
    child.once('error', (error) => {
      clearTimeout(timer)
      reject(error)
    })
    child.once('close', (code) => {
      clearTimeout(timer)
      try {
        assert.equal(code, expected, output)
        resolve()
      } catch (error) {
        reject(error)
      }
    })
  })
}
const runs = async () =>
  (await readFile(join(directory, 'runs.jsonl'), 'utf8'))
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
try {
  await run()
  assert.deepEqual((await runs()).map((row) => row.worker).sort(), ['first', 'second'])
  assert((await runs()).every((row) => row.decision === ''))
  await run()
  assert.equal((await runs()).length, 2)
  const first = entries[0],
    second = entries[1]
  await api(
    `/implementations/${first.implementation.id}/reviews`,
    'POST',
    { title: '拒否される要求', body: '' },
    first.key.api_key,
    403,
  )
  await api(
    `/implementations/${first.implementation.id}/complete`,
    'POST',
    undefined,
    first.key.api_key,
    403,
  )
  await api(`/developments/${first.dev.id}/workers/${first.key.id}`, 'PUT', {
    permissions: ['review'],
  })
  const review = await api(
    `/implementations/${first.implementation.id}/reviews`,
    'POST',
    { title: '確認', body: '' },
    first.key.api_key,
  )
  await api(`/reviews/${review.id}/comments`, 'POST', {
    body: '回答',
    decision: 'approved',
  })
  await run()
  assert.equal((await runs()).at(-1).event.type, 'review_comment_created')
  assert.equal((await runs()).at(-1).worker, 'first')
  assert.equal((await runs()).at(-1).decision, 'approved')
  const review2 = await api(
    `/implementations/${first.implementation.id}/reviews`,
    'POST',
    { title: '確認2', body: '' },
    first.key.api_key,
  )
  await api(`/reviews/${review2.id}/comments`, 'POST', {
    body: '回答2',
    decision: 'changes_requested',
  })
  await api(`/implementations/${second.implementation.id}/complete`, 'POST')
  const next = await api(`/developments/${second.dev.id}/apply`, 'POST')
  config.workers[0].on_review_comment = 'process.exit(7)'
  await run(1)
  assert.equal((await runs()).at(-1).event.implementation_id, next.id)
  config.workers[0].on_review_comment = command
  await run()
  assert.equal((await runs()).length, 5)
  assert.equal((await runs()).at(-1).decision, 'changes_requested')
  await run()
  assert.equal((await runs()).length, 5)
  // Run the actual resident loop against HTTP, then create an implementation
  // after monitoring starts. Abort only after its successful durable checkpoint.
  config.poll_interval_seconds = 0.1
  await writeFile(configFile, JSON.stringify(config))
  const residentConfig = await loadConfig(configFile, env)
  const store = await new StateStore(residentConfig.stateFile).open()
  const controller = new AbortController()
  let processed,
    timedOut = false
  const originalCheckpoint = store.checkpoint.bind(store)
  store.checkpoint = async (worker, cursor) => {
    await originalCheckpoint(worker, cursor)
    if (processed === cursor) controller.abort()
  }
  const timer = setTimeout(() => {
    timedOut = true
    controller.abort()
  }, 10000)
  const resident = runDaemon(residentConfig.workers, store, {
    signal: controller.signal,
    log: () => {},
    runHook: async (worker, event, signal) => {
      await executeHook(worker, event, signal)
      processed = event.sequence
    },
  })
  try {
    await api(`/implementations/${first.implementation.id}/complete`, 'POST')
    first.implementation = await api(`/developments/${first.dev.id}/apply`, 'POST')
    await resident
    assert.equal(timedOut, false)
    assert.equal((await runs()).length, 6)
    assert.equal((await runs()).at(-1).event.implementation_id, first.implementation.id)
  } finally {
    controller.abort()
    clearTimeout(timer)
    await resident.catch(() => {})
    await store.close()
  }
  await api(`/developments/${first.dev.id}/workers/${first.key.id}`, 'PUT', {
    permissions: ['complete'],
  })
  await api(
    `/implementations/${first.implementation.id}/reviews`,
    'POST',
    { title: '権限剥奪', body: '' },
    first.key.api_key,
    403,
  )
  await api(
    `/implementations/${first.implementation.id}/complete`,
    'POST',
    undefined,
    first.key.api_key,
  )
  await api(`/developments/${first.dev.id}/workers/${first.key.id}`, 'DELETE')
  await api('/worker/events', 'GET', undefined, first.key.api_key, 401)
  console.log(
    'PASS: CLI複数キー・実装開始・新規回答・再起動の重複抑制・失敗時の再試行・キー別の独立実行・API権限変更・失効',
  )
} finally {
  await rm(directory, { recursive: true, force: true })
}
