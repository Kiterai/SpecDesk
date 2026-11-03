import test from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { parseConfig } from '../src/config.mjs'
import { StateStore, StateError } from '../src/state.mjs'
import { executeHook, fetchEvents, pollWorker, runDaemon, validatePage } from '../src/runner.mjs'

const signal = () => new AbortController().signal
const event = (sequence, type = 'implementation_started') => ({
  sequence,
  type,
  development_id: 'd',
  implementation_id: 'i',
  ...(type === 'review_comment_created' ? { review_id: 'r', comment_id: 'c' } : {}),
})
const page = (cursor, events = [], has_more = false) => ({
  cursor,
  events,
  has_more,
  worker_id: 'w',
  development_id: 'd',
})
const worker = () =>
  parseConfig(
    {
      workers: [
        {
          name: 'test',
          server_url: 'http://localhost:18080',
          api_key: 'secret-key',
          on_implementation: 'run',
          on_review_comment: 'respond',
        },
      ],
    },
    resolve('config.json'),
  ).workers[0]
const quiet = () => {}

test('bootstrap runs current active implementation once, skips past comments, and resumes at saved cursor', async () => {
  const w = worker(),
    seen = [],
    cursors = []
  let cursor
  const store = {
    cursor: () => cursor,
    checkpoint: async (_, value) => {
      cursor = value
    },
  }
  const fetchPage = async (_, after) => {
    cursors.push(after)
    return after === undefined
      ? page(10, [event(2)])
      : after === 10
        ? page(11, [event(11, 'review_comment_created')])
        : page(11)
  }
  const options = {
    fetchPage,
    runHook: async (_, e) => {
      seen.push(e.type)
    },
    log: quiet,
  }
  await pollWorker(w, store, signal(), options)
  assert.equal(cursor, 10)
  await pollWorker(w, store, signal(), options)
  await pollWorker(w, store, signal(), options)
  assert.deepEqual(seen, ['implementation_started', 'review_comment_created'])
  assert.deepEqual(cursors, [undefined, 10, 11])
})

test('failed commands retain their position; successful earlier events are not repeated; empty filtered pages advance', async () => {
  let cursor = 1,
    fail = true
  const attempts = []
  const store = {
    cursor: () => cursor,
    checkpoint: async (_, value) => {
      cursor = value
    },
  }
  const fetchPage = async (_, after) =>
    after < 3
      ? page(
          3,
          [event(2), event(3, 'review_comment_created')].filter((e) => e.sequence > after),
          true,
        )
      : after === 3
        ? page(9, [], true)
        : page(10)
  const options = {
    fetchPage,
    runHook: async (_, e) => {
      attempts.push(e.sequence)
      if (e.sequence === 3 && fail) throw new Error('failed')
    },
    log: quiet,
  }
  await assert.rejects(pollWorker(worker(), store, signal(), options))
  assert.equal(cursor, 2)
  fail = false
  await pollWorker(worker(), store, signal(), options)
  assert.deepEqual(attempts, [2, 3, 3])
  assert.equal(cursor, 10)
})

test('separate keys continue independently when one key fails; fatal state errors stop all loops', async () => {
  const w = worker(),
    second = { ...w, name: 'second' },
    done = []
  const store = {
    cursor: () => 0,
    checkpoint: async (name) => {
      done.push(name.name)
    },
  }
  const code = await runDaemon([w, second], store, {
    once: true,
    signal: signal(),
    log: quiet,
    error: quiet,
    fetchPage: async (item) => {
      if (item.name === 'test') throw new Error('HTTP 401')
      return page(1, [event(1)])
    },
    runHook: async () => {},
  })
  assert.equal(code, 1)
  assert(done.includes('second'))
  await assert.rejects(
    runDaemon(
      [w],
      {
        cursor: () => 0,
        checkpoint: async () => {
          throw new StateError('disk full')
        },
      },
      {
        once: true,
        signal: signal(),
        log: quiet,
        fetchPage: async () => page(1),
        runHook: async () => {},
      },
    ),
    StateError,
  )
})

test('event order and cursor validation reject malformed or non-progressing data', () => {
  assert.throws(() => validatePage(page(2, [event(2), event(1)]), 0))
  assert.throws(() => validatePage(page(1, [event(2)]), 0))
  assert.throws(() => validatePage(page(2, [], true), 2))
  assert.throws(() => validatePage(page(2, [{ ...event(2), development_id: 'other' }]), 0))
  assert.throws(() => validatePage(page(0), 1))
  assert.throws(() => validatePage(page(1, [{ ...event(1), type: 'run_arbitrary_command' }]), 0))
})

test('resident loop polls later events without overlapping one key and stops on abort', async () => {
  const controller = new AbortController(),
    w = { ...worker(), pollSeconds: 0.1 }
  let cursor = 0,
    calls = 0,
    active = 0,
    maximum = 0
  const store = {
    cursor: () => cursor,
    checkpoint: async (_, next) => {
      cursor = next
      if (next === 2) controller.abort()
    },
  }
  await runDaemon([w], store, {
    signal: controller.signal,
    log: quiet,
    error: quiet,
    fetchPage: async (_, after) => {
      calls++
      return after === 0 ? page(1, [event(1)]) : page(2, [event(2, 'review_comment_created')])
    },
    runHook: async () => {
      active++
      maximum = Math.max(maximum, active)
      await Promise.resolve()
      active--
    },
  })
  assert.equal(cursor, 2)
  assert.equal(calls, 2)
  assert.equal(maximum, 1)
})

test('HTTP requests use the right Bearer key and reject redirects and invalid status without leaking response bodies', async () => {
  let mode = 'ok',
    authorization
  const server = createServer((req, res) => {
    authorization = req.headers.authorization
    if (mode === 'redirect') {
      res.writeHead(302, { Location: '/unexpected' })
      res.end()
      return
    }
    if (mode === 'denied') {
      res.writeHead(401)
      res.end('secret-key')
      return
    }
    res.setHeader('Content-Type', 'application/json')
    res.end(JSON.stringify(page(0)))
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  try {
    const w = {
      ...worker(),
      serverUrl: `http://127.0.0.1:${server.address().port}`,
    }
    await fetchEvents(w, 0, signal())
    assert.equal(authorization, 'Bearer secret-key')
    mode = 'denied'
    await assert.rejects(
      fetchEvents(w, 0, signal()),
      (error) => /HTTP 401/.test(error.message) && !error.message.includes('secret-key'),
    )
    mode = 'redirect'
    await assert.rejects(fetchEvents(w, 0, signal()), /接続できません/)
  } finally {
    await new Promise((resolve) => server.close(resolve))
  }
})

test('real child commands receive JSON and per-key environment; server text is never executed', async () => {
  await mkdir('.cache', { recursive: true })
  const temporary = await mkdtemp(resolve('.cache/hook-'))
  try {
    const w = { ...worker(), cwd: temporary, shell: [process.execPath, '-e'] }
    const command =
      "const fs=require('node:fs');const event=JSON.parse(fs.readFileSync(0,'utf8'));fs.writeFileSync('result.json',JSON.stringify({event,key:process.env.SPECDESK_API_KEY,worker:process.env.SPECDESK_WORKER_NAME,implementation:process.env.SPECDESK_IMPLEMENTATION_ID}))"
    w.handlers = { on_implementation: command }
    await executeHook(w, { ...event(1), untrusted: '$(touch injected); & exit 9' }, signal())
    const result = JSON.parse(await readFile(join(temporary, 'result.json'), 'utf8'))
    assert.equal(result.event.untrusted, '$(touch injected); & exit 9')
    assert.equal(result.key, 'secret-key')
    assert.equal(result.worker, 'test')
    assert.equal(result.implementation, 'i')
    await executeHook(w, event(2, 'review_comment_created'), signal()) // no handler
    await assert.rejects(
      executeHook({ ...w, handlers: { on_implementation: 'process.exit(7)' } }, event(1), signal()),
      /終了コード7/,
    )
    await assert.rejects(
      executeHook(
        {
          ...w,
          commandSeconds: 0.1,
          handlers: { on_implementation: 'setInterval(()=>{},1000)' },
        },
        event(1),
        signal(),
      ),
      /タイムアウト/,
    )
    const controller = new AbortController()
    const running = executeHook(
      { ...w, handlers: { on_implementation: 'setInterval(()=>{},1000)' } },
      event(1),
      controller.signal,
    )
    controller.abort(new Error('shutdown'))
    await assert.rejects(running, /shutdown/)
  } finally {
    await rm(temporary, { recursive: true, force: true })
  }
})

test('review decisions are exported to child commands; non-review and unknown results are empty', async () => {
  await mkdir('.cache', { recursive: true })
  const temporary = await mkdtemp(resolve('.cache/decision-'))
  try {
    const command =
      "require('node:fs').writeFileSync('decision.txt',process.env.SPECDESK_REVIEW_DECISION)"
    const w = {
      ...worker(),
      cwd: temporary,
      shell: [process.execPath, '-e'],
      handlers: { on_implementation: command, on_review_comment: command },
    }
    for (const decision of ['approved', 'changes_requested']) {
      await executeHook(w, { ...event(1, 'review_comment_created'), decision }, signal())
      assert.equal(await readFile(join(temporary, 'decision.txt'), 'utf8'), decision)
    }
    for (const input of [
      event(1),
      { ...event(1), decision: 'approved' },
      { ...event(1, 'review_comment_created'), decision: 'unknown' },
    ]) {
      await executeHook(w, input, signal())
      assert.equal(await readFile(join(temporary, 'decision.txt'), 'utf8'), '')
    }
  } finally {
    await rm(temporary, { recursive: true, force: true })
  }
})

test('the platform default shell supports successful and failed commands', async () => {
  const w = worker()
  await executeHook({ ...w, handlers: { on_implementation: 'exit 0' } }, event(1), signal())
  await assert.rejects(
    executeHook({ ...w, handlers: { on_implementation: 'exit 7' } }, event(1), signal()),
    /終了コード7/,
  )
})

test('real shell execution and durable cursor resume work together after restart', async () => {
  await mkdir('.cache', { recursive: true })
  const temporary = await mkdtemp(resolve('.cache/resume-'))
  let store
  try {
    const w = {
      ...worker(),
      cwd: temporary,
      shell: [process.execPath, '-e'],
      handlers: {
        on_implementation:
          "require('node:fs').appendFileSync('runs.txt',process.env.SPECDESK_EVENT_ID+'\\n')",
      },
    }
    const filename = join(temporary, 'state.json')
    store = await new StateStore(filename).open()
    const fetchPage = async (_, after) => (after === undefined ? page(1, [event(1)]) : page(1))
    await pollWorker(w, store, signal(), { fetchPage, log: quiet })
    await store.close()
    store = await new StateStore(filename).open()
    await pollWorker(w, store, signal(), { fetchPage, log: quiet })
    assert.equal(await readFile(join(temporary, 'runs.txt'), 'utf8'), '1\n')
  } finally {
    await store?.close()
    await rm(temporary, { recursive: true, force: true })
  }
})
