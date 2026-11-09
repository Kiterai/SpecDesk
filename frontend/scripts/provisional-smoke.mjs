// Disposable test database only. No email dependency.
import assert from 'node:assert/strict'
import { LoroDoc } from 'loro-crdt'
import WebSocket from 'ws'
import { HttpsProxyAgent } from 'https-proxy-agent'

const base = process.env.SMOKE_URL || 'http://localhost:18080'
const timeout = 10000
let cookie = ''
async function request(path, method = 'GET', body, key, expected = 200) {
  const response = await fetch(`${base}/api${path}`, {
    method,
    headers: {
      Origin: base,
      Cookie: cookie,
      'Content-Type': 'application/json',
      ...(key ? { Authorization: `Bearer ${key}` } : {}),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  assert.equal(response.status, expected, `${method} ${path}: ${await response.clone().text()}`)
  if (response.headers.has('set-cookie')) cookie = response.headers.get('set-cookie').split(';')[0]
  return response.json()
}
function connect(sid) {
  const proxy = process.env.HTTPS_PROXY || process.env.HTTP_PROXY
  const ws = new WebSocket(`${base.replace('http', 'ws')}/api/specs/${sid}/ws`, {
    headers: { Cookie: cookie, Origin: base },
    ...(proxy ? { agent: new HttpsProxyAgent(proxy) } : {}),
  })
  const messages = [],
    waiters = new Set()
  ws.on('error', () => {})
  ws.on('message', (data) => {
    const value = JSON.parse(data)
    messages.push(value)
    for (const notify of waiters) notify()
  })
  function wait(predicate) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        waiters.delete(check)
        reject(new Error('WebSocket timeout'))
      }, timeout)
      function check() {
        const index = messages.findIndex(predicate)
        if (index >= 0) {
          clearTimeout(timer)
          waiters.delete(check)
          resolve(messages.splice(index, 1)[0])
        }
      }
      waiters.add(check)
      check()
    })
  }
  return { ws, wait }
}
async function mcp(key, name, args = {}) {
  const response = await fetch(`${base}/api/mcp`, {
    method: 'POST',
    headers: {
      Origin: base,
      Authorization: `Bearer ${key}`,
      'Content-Type': 'application/json',
      Accept: 'application/json, text/event-stream',
    },
    body: JSON.stringify({
      jsonrpc: '2.0',
      id: 1,
      method: 'tools/call',
      params: { name, arguments: args },
    }),
  })
  assert.equal(response.status, 200)
  return (await response.json()).result
}

await request('/login', 'POST', {
  email: process.env.SMOKE_ADMIN_EMAIL || 'admin@example.test',
  password: process.env.SMOKE_ADMIN_PASSWORD || 'Test-only-password-2026',
})
const project = await request('/projects', 'POST', { name: `暫定仕様検証 ${Date.now()}` })
const spec = await request(`/projects/${project.id}/specs`, 'POST')
const dev = await request(`/projects/${project.id}/developments`, 'POST', {
  name: 'draft development',
  specs: [spec.id],
})
const other = await request(`/projects/${project.id}/developments`, 'POST', {
  name: 'other',
  specs: [spec.id],
})
const worker = await request(`/developments/${dev.id}/workers`, 'POST', {
  name: 'draft worker',
  permissions: [],
})
const otherWorker = await request(`/developments/${other.id}/workers`, 'POST', {
  name: 'other worker',
  permissions: [],
})
const key = worker.api_key
const created = await request(`/developments/${dev.id}/provisional-specs`, 'POST')
const sid = created.id
const sockets = []
try {
  const editor = connect(sid)
  sockets.push(editor.ws)
  assert.equal((await editor.wait((m) => m.type === 'access')).read_only, false)
  const initial = await editor.wait((m) => m.type === 'sync')
  const doc = new LoroDoc()
  doc.import(Buffer.from(initial.data, 'base64'))
  doc.getText('content').insert(0, '# user start\n本文🙂\n')
  editor.ws.send(
    JSON.stringify({ data: Buffer.from(doc.export({ mode: 'snapshot' })).toString('base64') }),
  )
  await editor.wait((m) => m.type === 'sync' && !m.authorship_full)
  await request(`/specs/${sid}`, 'PUT', { title: 'user draft' })
  const read = await request(`/worker/provisional-specs/${sid}`, 'GET', undefined, key)
  assert.equal(read.body, '# user start\n本文🙂\n')
  const projectDetail = await request(`/projects/${project.id}`)
  assert(!projectDetail.specs.some((s) => s.id === sid))
  await request(`/developments/${other.id}/specs`, 'POST', { specs: [sid] }, undefined, 400)
  const png = Buffer.from('R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7', 'base64')
  const form = () => {
    const data = new FormData()
    data.append('file', new Blob([png], { type: 'image/png' }), 'draft.png')
    return data
  }
  const uploaded = await fetch(`${base}/api/specs/${sid}/assets`, {
    method: 'POST',
    headers: { Cookie: cookie, Origin: base },
    body: form(),
  })
  assert.equal(uploaded.status, 200)
  const image = await uploaded.json()
  const implementation = await request(`/developments/${dev.id}/apply`, 'POST')
  assert.equal((await editor.wait((m) => m.type === 'access')).read_only, true)
  await request(`/specs/${sid}`, 'PUT', { title: 'blocked' }, undefined, 409)
  await request(`/specs/${sid}`, 'DELETE', undefined, undefined, 409)
  await request(`/assets/${image.id}`, 'DELETE', undefined, undefined, 409)
  const rejected = await fetch(`${base}/api/specs/${sid}/assets`, {
    method: 'POST',
    headers: { Cookie: cookie, Origin: base },
    body: form(),
  })
  assert.equal(rejected.status, 409)
  await request(`/developments/${dev.id}/provisional-specs`, 'POST', undefined, undefined, 409)
  doc.getText('content').insert(0, 'blocked')
  editor.ws.send(
    JSON.stringify({ data: Buffer.from(doc.export({ mode: 'snapshot' })).toString('base64') }),
  )
  await editor.wait((m) => m.type === 'error')
  const viewer = connect(sid)
  sockets.push(viewer.ws)
  assert.equal((await viewer.wait((m) => m.type === 'access')).read_only, true)
  await viewer.wait((m) => m.type === 'sync')
  const current = await request(`/worker/provisional-specs/${sid}`, 'GET', undefined, key)
  const updated = await mcp(key, 'update_provisional_spec', {
    spec_id: sid,
    expected_updated: current.updated,
    title: 'worker draft',
    body: '# worker finish\n本文🙂\n',
  })
  assert.equal(updated.isError, false)
  await viewer.wait((m) => m.type === 'sync')
  await request(
    `/worker/provisional-specs/${sid}`,
    'PUT',
    { expected_updated: current.updated, body: 'stale' },
    key,
    409,
  )
  await request(`/worker/provisional-specs/${sid}`, 'GET', undefined, otherWorker.api_key, 403)
  await request(`/worker/provisional-specs/${spec.id}`, 'GET', undefined, key, 403)
  const draft = await mcp(key, 'create_provisional_spec', {
    title: 'added during implementation',
    body: 'new',
  })
  assert.equal(draft.isError, false)
  const draftId = draft.structuredContent.id
  const history = await mcp(key, 'get_provisional_spec_history', { spec_id: sid })
  assert(history.structuredContent.some((r) => r.user_name === 'draft worker'))
  const listing = await mcp(key, 'list_provisional_specs')
  assert.equal(listing.structuredContent.length, 2)
  await request(`/implementations/${implementation.id}/complete`, 'POST')
  assert.equal((await viewer.wait((m) => m.type === 'access')).read_only, false)
  const ending = await mcp(key, 'get_implementation_completion_diff', {
    implementation_id: implementation.id,
  })
  assert.equal(ending.isError, false)
  assert(
    ending.structuredContent.specs.some(
      (s) => s.spec_id === sid && s.current.body === '# worker finish\n本文🙂\n' && s.provisional,
    ),
  )
  assert(ending.structuredContent.specs.some((s) => s.spec_id === draftId && s.change === 'added'))
  const start = await request(`/implementations/${implementation.id}/diff`)
  assert(start.specs.some((s) => s.spec_id === sid && s.current.body === '# user start\n本文🙂\n'))
  const endImage = await fetch(
    `${base}/api/implementations/${implementation.id}/end-assets/${image.id}`,
    { headers: { Cookie: cookie } },
  )
  assert.equal(endImage.status, 200)
  const endImageMcp = await mcp(key, 'get_implementation_end_image', {
    implementation_id: implementation.id,
    asset_id: image.id,
  })
  assert.equal(endImageMcp.content[0].type, 'image')
  const deleted = await mcp(key, 'delete_provisional_spec', {
    spec_id: draftId,
    expected_updated: draft.structuredContent.updated,
  })
  assert.equal(deleted.isError, false)
  await request(`/specs/${sid}`, 'DELETE')
  assert.deepEqual(
    await request(`/implementations/${implementation.id}/completion-diff`),
    ending.structuredContent,
  )
  await request(`/developments/${dev.id}`, 'DELETE')
  assert.equal((await request(`/projects/${project.id}`)).specs.length, 1)
  console.log(
    'PASS: 暫定仕様書の共同編集・実装中ロック（既存WS/タイトル/画像/削除）・スコープ・競合・MCP CRUD/履歴/画像・開始/完了diffの固定・開発削除',
  )
} finally {
  for (const ws of sockets) ws.terminate()
}
