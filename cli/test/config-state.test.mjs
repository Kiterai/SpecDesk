import test from 'node:test'
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { parseConfig, loadConfig } from '../src/config.mjs'
import { StateStore } from '../src/state.mjs'

const raw = () => ({
  workers: [
    {
      name: 'backend',
      server_url: 'http://localhost:18080',
      api_key_env: 'KEY',
      on_implementation: 'run-local',
    },
  ],
})

test('config supports independent keys, safe URL policy, shells and relative paths', () => {
  const value = raw()
  value.workers.push({
    name: 'frontend',
    server_url: 'https://example.test/specdesk/',
    api_key: 'second-key',
    cwd: '../frontend',
    shell: ['bash', '-lc'],
    on_review_comment: 'respond',
  })
  const parsed = parseConfig(value, resolve('config/example.json'), {
    KEY: 'first-key',
  })
  assert.equal(parsed.workers.length, 2)
  assert.notEqual(parsed.workers[0].source, parsed.workers[1].source)
  assert.equal(parsed.workers[1].serverUrl, 'https://example.test/specdesk')
  assert.equal(parsed.workers[1].cwd, resolve('frontend'))
  assert.equal(parsed.workers[0].apiKey, 'first-key')
  assert.deepEqual(parsed.workers[1].shell, ['bash', '-lc'])
  assert.equal(parsed.stateFile, resolve('config/.specdesk-worker-state.json'))
})

test('invalid config, missing secrets, typo keys and unsafe URLs fail closed', () => {
  for (const modify of [
    (v) => {
      v.workers[0].server_url = 'http://remote.example.test'
    },
    (v) => {
      v.workers[0].server_url = 'https://user:secret@example.test'
    },
    (v) => {
      v.workers[0].server_url = 'https://example.test?key=secret'
    },
    (v) => {
      v.workers[0].api_key = 'also-set'
    },
    (v) => {
      v.workers[0].shell = 'bash'
    },
    (v) => {
      v.workers[0].on_implementaton = 'typo'
    },
    (v) => {
      v.workers.push({ ...v.workers[0] })
    },
    (v) => {
      v.poll_interval_seconds = 0
    },
    (v) => {
      v.state_file = 'config.json'
    },
    (v) => {
      delete v.workers[0].on_implementation
    },
  ]) {
    const value = raw()
    modify(value)
    assert.throws(() => parseConfig(value, 'config.json', { KEY: 'secret' }))
  }
  assert.throws(() => parseConfig(raw(), 'config.json', {}))
  const allowed = raw()
  allowed.workers[0].server_url = 'http://private.example.test'
  allowed.workers[0].allow_insecure_http = true
  assert.equal(parseConfig(allowed, 'config.json', { KEY: 'secret' }).workers.length, 1)
})

test('state checkpoints are atomic, per-key, private, restartable and exclusively locked', async () => {
  await mkdir('.cache', { recursive: true })
  const temporary = await mkdtemp(resolve('.cache/state-'))
  const filename = join(temporary, 'state.json')
  let store
  try {
    const workers = parseConfig(raw(), join(temporary, 'config.json'), {
      KEY: 'private-api-key',
    }).workers
    const first = workers[0],
      second = { ...first, name: 'second', source: 'a'.repeat(64) }
    store = await new StateStore(filename).open()
    await assert.rejects(new StateStore(filename).open(), /ロック/)
    await Promise.all([store.checkpoint(first, 5), store.checkpoint(second, 8)])
    assert.equal(store.cursor(first), 5)
    assert.equal(store.cursor({ ...first, source: 'b'.repeat(64) }), undefined)
    assert.equal((await readFile(filename, 'utf8')).includes('private-api-key'), false)
    await store.close()
    store = await new StateStore(filename).open()
    assert.equal(store.cursor(first), 5)
    assert.equal(store.cursor(second), 8)
    await store.close()
    await writeFile(filename, 'corrupt')
    await assert.rejects(new StateStore(filename).open(), /読み込めません/)
    store = await new StateStore(filename).open({ reset: true })
    assert.equal(store.cursor(first), undefined)
    const configFile = join(temporary, 'config.json')
    await writeFile(configFile, JSON.stringify(raw()))
    assert.equal((await loadConfig(configFile, { KEY: 'secret' })).workers.length, 1)
  } finally {
    await store?.close()
    await rm(temporary, { recursive: true, force: true })
  }
})
