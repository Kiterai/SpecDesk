// Run only against an isolated test database. Sends mail to a local SMTP capture server.
import assert from 'node:assert/strict'
import net from 'node:net'
import { LoroDoc } from 'loro-crdt'
import WebSocket from 'ws'
import { HttpsProxyAgent } from 'https-proxy-agent'

const base = process.env.SMOKE_URL || 'http://localhost:18080'
const adminEmail = process.env.SMOKE_ADMIN_EMAIL || 'admin@example.test'
const adminPassword = process.env.SMOKE_ADMIN_PASSWORD || 'Test-only-password-2026'
const smtpPort = Number(process.env.SMOKE_SMTP_PORT || 1025)
const timeout = 10_000
const skipMail = process.env.SMOKE_SKIP_MAIL === '1'
const suffix = Date.now()
const messages = []
const smtp = net.createServer((socket) => {
  socket.setEncoding('utf8')
  socket.write('220 localhost test SMTP\r\n')
  let buffer = '',
    dataMode = false,
    content = ''
  socket.on('data', (chunk) => {
    buffer += chunk
    while (buffer.includes('\r\n')) {
      const end = buffer.indexOf('\r\n'),
        line = buffer.slice(0, end)
      buffer = buffer.slice(end + 2)
      if (dataMode) {
        if (line === '.') {
          messages.push(content)
          content = ''
          dataMode = false
          socket.write('250 accepted\r\n')
        } else content += `${line}\r\n`
      } else if (/^EHLO|^HELO/i.test(line)) socket.write('250-localhost\r\n250 SIZE 10000000\r\n')
      else if (/^DATA/i.test(line)) {
        dataMode = true
        socket.write('354 send data\r\n')
      } else if (/^QUIT/i.test(line)) {
        socket.end('221 bye\r\n')
      } else socket.write('250 ok\r\n')
    }
  })
})
const sockets = []
function session() {
  let cookie = ''
  return async (path, method = 'GET', body, expected = 200) => {
    const response = await fetch(`${base}/api${path}`, {
      method,
      headers: {
        Cookie: cookie,
        Origin: base,
        ...(body instanceof FormData ? {} : { 'Content-Type': 'application/json' }),
      },
      body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body),
      signal: AbortSignal.timeout(timeout),
    })
    if (response.headers.has('set-cookie'))
      cookie = response.headers.get('set-cookie').split(';')[0]
    assert.equal(response.status, expected, `${method} ${path}: ${await response.clone().text()}`)
    if (path === '/login' && expected === 200) return cookie
    if (response.headers.get('content-type')?.includes('application/json')) return response.json()
    return response
  }
}
function lastToken(path) {
  const message = messages.at(-1)
  const content = message.slice(message.indexOf('\r\n\r\n') + 4)
  const raw = /Content-Transfer-Encoding:\s*base64/i.test(message)
    ? Buffer.from(content, 'base64').toString('utf8')
    : content
        .replace(/=\r\n/g, '')
        .replace(/=([0-9A-F]{2})/g, (_, hex) => String.fromCharCode(parseInt(hex, 16)))
  const token = raw.match(new RegExp(`/${path}\\?token=([a-z0-9-]+)`))?.[1]
  assert.ok(token, `missing ${path} token in captured message`)
  return token
}
async function collaborative(cookie, sid) {
  const proxy = process.env.HTTPS_PROXY || process.env.HTTP_PROXY
  const ws = new WebSocket(`${base.replace('http', 'ws')}/api/specs/${sid}/ws`, {
    headers: { Cookie: cookie, Origin: base },
    ...(proxy ? { agent: new HttpsProxyAgent(proxy) } : {}),
  })
  sockets.push(ws)
  const doc = new LoroDoc()
  const waiters = []
  const received = []
  const authorship = new Map()
  let clientId = '',
    cursors = []
  let failure
  let closed = false
  ws.on('close', () => {
    closed = true
    for (const check of [...waiters]) check()
  })
  ws.on('error', (error) => {
    failure = error
    for (const check of [...waiters]) check()
  })
  ws.on('message', (raw) => {
    const message = JSON.parse(raw)
    received.push(message)
    if (message.type === 'hello') clientId = message.client_id
    if (message.type === 'cursors') cursors = message.cursors
    if (message.type === 'sync') {
      doc.import(Buffer.from(message.data, 'base64'))
      if (message.authorship_full) authorship.clear()
      for (const record of message.authorship || [])
        authorship.set(`${record.peer}:${record.start}`, record)
    }
    for (const check of [...waiters]) check()
  })
  function wait(predicate) {
    if (predicate()) return Promise.resolve()
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error('WebSocket synchronization timeout')),
        timeout,
      )
      const check = () => {
        if (failure || predicate()) {
          clearTimeout(timer)
          waiters.splice(waiters.indexOf(check), 1)
          if (failure) reject(failure)
          else resolve()
        }
      }
      waiters.push(check)
    })
  }
  await wait(() => received.some((m) => m.type === 'sync'))
  return {
    doc,
    wait,
    received,
    isClosed: () => closed,
    clientId: () => clientId,
    cursors: () => cursors,
    authorship,
    moveCursor(position) {
      const cursor = doc.getText('content').getCursor(position, 0)
      const encoded = Buffer.from(cursor.encode()).toString('base64')
      cursor.free()
      ws.send(
        JSON.stringify({
          type: 'cursor',
          anchor: encoded,
          head: encoded,
          user_name: 'forged-name',
        }),
      )
    },
    hideCursor() {
      ws.send(JSON.stringify({ type: 'cursor', anchor: null, head: null }))
    },
    send() {
      ws.send(
        JSON.stringify({ data: Buffer.from(doc.export({ mode: 'snapshot' })).toString('base64') }),
      )
    },
  }
}
await new Promise((resolve, reject) => {
  smtp.once('error', reject)
  smtp.listen(smtpPort, '127.0.0.1', resolve)
})
try {
  const admin = session(),
    anonymous = session(),
    member = session()
  await anonymous('/projects', 'GET', undefined, 401)
  const authConfig = await anonymous('/auth/config')
  if (!authConfig.allow_signup)
    await anonymous('/signup', 'POST', { email: `signup-${suffix}@example.test` }, 403)
  await admin('/login', 'POST', { email: adminEmail, password: 'wrong' }, 400)
  const cookie = await admin('/login', 'POST', { email: adminEmail, password: adminPassword })
  const me = await admin('/me')
  assert.match(me.account_id, /^[A-Za-z0-9_]+$/)
  const idChange = { name: me.name, email: me.email, account_id: `Smoke_${suffix}` }
  await admin('/me', 'PUT', idChange, 400)
  await admin('/me', 'PUT', { ...idChange, confirm_account_id_change: true })
  assert.equal((await admin('/me')).account_id, idChange.account_id)
  const directory = await admin('/users')
  assert(directory.every((u) => !('email' in u)))
  assert.equal(directory.find((u) => u.id === me.id).account_id, idChange.account_id)
  await admin('/me', 'PUT', {
    ...idChange,
    account_id: me.account_id,
    confirm_account_id_change: true,
  })
  assert.equal(me.admin, true)
  const crossOrigin = await fetch(`${base}/api/projects`, {
    method: 'POST',
    headers: {
      Origin: 'https://invalid.example',
      'Content-Type': 'application/json',
      Cookie: cookie,
    },
    body: JSON.stringify({ name: 'forbidden' }),
  })
  assert.equal(crossOrigin.status, 403)
  const project = await admin('/projects', 'POST', { name: `検証 ${suffix}` })
  const managedProject = await admin(`/projects/${project.id}/members`)
  assert.equal(managedProject.members[0].id, me.id)
  assert.equal(managedProject.members[0].manager, true)
  assert.equal((await admin(`/projects/${project.id}`)).can_manage_members, true)
  await admin(`/projects/${project.id}/members/${me.id}`, 'DELETE', undefined, 400)
  const spec = await admin(`/projects/${project.id}/specs`, 'POST')
  await admin(`/specs/${spec.id}`, 'PUT', { title: '共同編集の検証' })
  const dev = await admin(`/projects/${project.id}/developments`, 'POST', {
    name: 'v1.0',
    specs: [spec.id],
  })
  assert.equal((await admin(`/developments/${dev.id}`)).specs[0].applied, null)
  const first = await collaborative(cookie, spec.id),
    second = await collaborative(cookie, spec.id)
  first.doc.getText('content').insert(0, '# 仕様書\n共同編集 🙂\n')
  first.doc.commit()
  first.send()
  await second.wait(() => second.doc.getText('content').toString().includes('共同編集'))
  await first.wait(() => first.received.filter((m) => m.type === 'sync').length >= 2)
  assert.equal((await admin(`/specs/${spec.id}`)).body, second.doc.getText('content').toString())
  const implementation = await admin(`/developments/${dev.id}/apply`, 'POST')
  assert.equal(implementation.status, 'in_progress')
  await admin(`/developments/${dev.id}/apply`, 'POST', undefined, 409)
  let state = await admin(`/developments/${dev.id}`)
  assert.ok(state.specs[0].updated <= state.specs[0].applied)
  first.doc.getText('content').insert(0, 'A\n')
  first.doc.commit()
  second.doc.getText('content').insert(0, 'B\n')
  second.doc.commit()
  first.send()
  second.send()
  await first.wait(() => first.doc.getText('content').toString().includes('B\n'))
  await second.wait(() => second.doc.getText('content').toString().includes('A\n'))
  assert.equal(first.doc.getText('content').toString(), second.doc.getText('content').toString())
  state = await admin(`/developments/${dev.id}`)
  assert.ok(state.specs[0].updated > state.specs[0].applied)
  assert.equal(
    (await admin(`/implementations/${implementation.id}`)).specs[0].body,
    '# 仕様書\n共同編集 🙂\n',
  )
  const groupedHistory = await admin(`/specs/${spec.id}/history`)
  assert.ok(groupedHistory.some((revision) => revision.patches?.length))
  const beforeCursor = await admin(`/specs/${spec.id}`)
  first.moveCursor(0)
  await second.wait(() => second.cursors().some((cursor) => cursor.client_id === first.clientId()))
  const remote = second.cursors().find((cursor) => cursor.client_id === first.clientId())
  assert.equal(remote.user_name, me.name)
  assert.equal(remote.user_id, me.id)
  assert.equal((await admin(`/specs/${spec.id}`)).updated, beforeCursor.updated)
  assert.equal((await admin(`/specs/${spec.id}/history`)).length, groupedHistory.length)
  assert.ok(second.authorship.size > 0)
  assert.ok([...second.authorship.values()].every((record) => record.user_id === me.id))
  first.hideCursor()
  await second.wait(() => !second.cursors().some((cursor) => cursor.client_id === first.clientId()))
  const image = Buffer.from('R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7', 'base64')
  const form = new FormData()
  form.append('file', new Blob([image], { type: 'image/gif' }), 'test.gif')
  const asset = await admin(`/specs/${spec.id}/assets`, 'POST', form)
  assert.equal((await admin(`/assets/${asset.id}`)).headers.get('content-type'), 'image/png')
  await admin(`/assets/${asset.id}`, 'DELETE')
  const registration = await admin(`/developments/${dev.id}/workers`, 'POST', {
    permissions: ['review', 'complete'],
    name: '検証ワーカー',
  })
  async function worker(path, method = 'GET', body, expected = 200) {
    const response = await fetch(`${base}/api${path}`, {
      method,
      headers: {
        Authorization: `Bearer ${registration.api_key}`,
        Origin: base,
        'Content-Type': 'application/json',
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeout),
    })
    assert.equal(response.status, expected, `${method} ${path}: ${await response.clone().text()}`)
    return response.headers.get('content-type')?.includes('application/json')
      ? response.json()
      : response
  }
  let rpcId = 0
  async function mcp(method, params = {}, expected = 200, notification = false) {
    const message = { jsonrpc: '2.0', ...(!notification ? { id: ++rpcId } : {}), method, params }
    const response = await fetch(`${base}/api/mcp`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${registration.api_key}`,
        Origin: base,
        'Content-Type': 'application/json',
        Accept: 'application/json, text/event-stream',
        'MCP-Protocol-Version': '2025-11-25',
      },
      body: JSON.stringify(message),
      signal: AbortSignal.timeout(timeout),
    })
    assert.equal(response.status, expected, `MCP ${method}: ${await response.clone().text()}`)
    if (notification) {
      assert.equal(await response.text(), '')
      return
    }
    const result = await response.json()
    if (expected === 200) assert.equal(result.id, message.id)
    return result
  }
  async function tool(name, args = {}) {
    const response = await mcp('tools/call', { name, arguments: args })
    assert.equal(response.error, undefined)
    assert.equal(response.result.isError, false, JSON.stringify(response.result))
    return response.result
  }
  const initialized = await mcp('initialize', {
    protocolVersion: '2025-11-25',
    capabilities: {},
    clientInfo: { name: 'SpecDesk smoke', version: '1' },
  })
  assert.equal(initialized.result.protocolVersion, '2025-11-25')
  await mcp('notifications/initialized', {}, 202, true)
  assert.equal((await mcp('tools/list')).result.tools.length, 18)
  assert.equal((await tool('get_development')).structuredContent.id, dev.id)
  const initialDiff = await worker(`/implementations/${implementation.id}/diff`)
  assert.equal(initialDiff.initial, true)
  assert.equal(initialDiff.specs[0].change, 'added')
  assert.equal(
    (await tool('get_implementation_diff', { implementation_id: implementation.id }))
      .structuredContent.specs[0].current.body,
    '# 仕様書\n共同編集 🙂\n',
  )
  assert.equal((await worker('/worker/development')).id, dev.id)
  assert.equal(
    (await worker(`/worker/specs/${spec.id}`)).body,
    first.doc.getText('content').toString(),
  )
  const unrelated = await admin(`/projects/${project.id}/specs`, 'POST')
  await worker(`/worker/specs/${unrelated.id}`, 'GET', undefined, 403)
  const denied = await mcp('tools/call', { name: 'get_spec', arguments: { spec_id: unrelated.id } })
  assert.equal(denied.result.isError, true)
  assert.equal(denied.result.structuredContent.status, 403)
  const getMcp = await fetch(`${base}/api/mcp`, {
    headers: { Authorization: `Bearer ${registration.api_key}` },
  })
  assert.equal(getMcp.status, 405)
  const details = await admin(`/developments/${dev.id}`)
  assert.equal(details.workers[0].api_key, undefined)
  assert.equal(details.workers[0].key_hash, undefined)
  const requestBody = {
    title: 'レビュー依頼',
    body: '# 確認してください',
    attachments: [{ name: '資料.txt', data: Buffer.from('添付資料').toString('base64') }],
  }
  const request = await worker(`/implementations/${implementation.id}/reviews`, 'POST', requestBody)
  let review = await admin(`/reviews/${request.id}`)
  assert.equal(review.status, 'open')
  assert.equal(await (await admin(`/review-files/${review.attachments[0].id}`)).text(), '添付資料')
  assert.ok((await admin(`/projects/${project.id}`)).reviews.some((r) => r.id === request.id))
  const homeReviews = await admin('/reviews')
  assert.ok(
    homeReviews.some(
      (r) => r.id === request.id && r.project_id === project.id && r.development_id === dev.id,
    ),
  )
  await anonymous('/reviews', 'GET', undefined, 401)
  await worker(`/reviews/${request.id}/comments`, 'POST', { body: 'OK', decision: 'approved' }, 403)
  await admin(`/reviews/${request.id}/comments`, 'POST', {
    body: '修正をお願いします',
    decision: 'changes_requested',
    attachments: [{ name: '回答.txt', data: 'YWJj' }],
  })
  review = await admin(`/reviews/${request.id}`)
  assert.equal(review.status, 'closed')
  assert.ok(!(await admin('/reviews')).some((r) => r.id === request.id))
  assert.equal(review.comments[0].decision, 'changes_requested')
  assert.equal(review.attachments.length, 2)
  assert.equal(
    (await tool('get_review', { review_id: request.id })).structuredContent.comments[0].decision,
    'changes_requested',
  )
  const mcpAttachment = await tool('get_review_attachment', { file_id: review.attachments[0].id })
  assert.equal(Buffer.from(mcpAttachment.content[0].resource.blob, 'base64').toString(), '添付資料')
  assert.equal((await admin(`/implementations/${implementation.id}`)).status, 'in_progress')
  const approved = await admin(`/implementations/${implementation.id}/reviews`, 'POST', {
    title: '再レビュー',
    body: '修正しました',
  })
  await admin(`/reviews/${approved.id}/comments`, 'POST', {
    body: '承認します',
    decision: 'approved',
  })
  const waiting = await worker(`/implementations/${implementation.id}/reviews`, 'POST', {
    title: '追加確認',
    body: '',
  })
  const mcpRequest = await tool('create_review_request', {
    implementation_id: implementation.id,
    title: 'MCPからのレビュー',
    body: '# 確認事項',
  })
  assert.equal(
    (await worker(`/reviews/${mcpRequest.structuredContent.id}`)).created_by,
    '検証ワーカー',
  )
  // The route must allow the JSON/Base64 overhead as well as the decoded limits.
  await worker(`/implementations/${implementation.id}/reviews`, 'POST', {
    title: '本文と添付の上限確認',
    body: 'x'.repeat(2 * 1024 * 1024),
    attachments: [{ name: 'limit.bin', data: Buffer.alloc(5 * 1024 * 1024).toString('base64') }],
  })
  const beforeComplete = (await admin(`/developments/${dev.id}`)).specs[0].applied
  await worker(`/implementations/${implementation.id}/complete`, 'POST')
  assert.equal((await admin(`/reviews/${waiting.id}`)).status, 'closed')
  const closedReviews = (await admin(`/implementations/${implementation.id}`)).reviews
  assert.equal(closedReviews.find((r) => r.id === request.id).decision, 'changes_requested')
  assert.equal(closedReviews.find((r) => r.id === approved.id).decision, 'approved')
  assert.equal(
    closedReviews.find((r) => r.id === waiting.id).close_reason,
    'implementation_completed',
  )
  assert.equal((await admin(`/developments/${dev.id}`)).specs[0].applied, beforeComplete)
  const next = await admin(`/developments/${dev.id}/apply`, 'POST')
  const nextDiff = await worker(`/implementations/${next.id}/diff`)
  assert.equal(nextDiff.previous_implementation_id, implementation.id)
  assert.equal(nextDiff.specs[0].change, 'modified')
  assert.ok(
    nextDiff.specs[0].unified_diff.includes('+A') && nextDiff.specs[0].unified_diff.includes('+B'),
  )
  assert.deepEqual(
    (await tool('get_implementation_diff', { implementation_id: next.id })).structuredContent,
    nextDiff,
  )
  const nextAsset = await admin(`/specs/${spec.id}/assets`, 'POST', form)
  const imageImplementation = await tool('get_spec_image', { asset_id: nextAsset.id })
  assert.equal(imageImplementation.content[0].type, 'image')
  await admin(`/assets/${nextAsset.id}`, 'DELETE')
  await tool('complete_implementation', { implementation_id: next.id })
  await admin(`/developments/${dev.id}/workers/${registration.id}`, 'DELETE')
  await worker('/worker/development', 'GET', undefined, 401)
  await mcp('ping', {}, 401)
  await admin(`/specs/${unrelated.id}`, 'DELETE')
  if (!skipMail) {
    if (authConfig.allow_signup) {
      const signupEmail = `signup-${suffix}@example.test`
      await anonymous('/signup', 'POST', { email: signupEmail })
      const signupToken = lastToken('register')
      assert.equal((await anonymous(`/tokens/${signupToken}`)).kind, 'signup')
      await anonymous('/tokens', 'POST', {
        token: signupToken,
        name: '公開登録',
        account_id: `signup_${suffix}`,
        password: 'Signup-password-2026',
      })
      await anonymous(
        '/tokens',
        'POST',
        {
          token: signupToken,
          name: '再利用',
          account_id: `signup_again_${suffix}`,
          password: 'Signup-password-2026',
        },
        400,
      )
    }
    const invitedEmail = `member-${suffix}@example.test`
    await admin('/admin/invite', 'POST', { email: invitedEmail })
    const invite = lastToken('register')
    await anonymous('/tokens', 'POST', {
      token: invite,
      name: '参加者',
      account_id: `member_${suffix}`,
      password: 'Member-password-2026',
    })
    await anonymous(
      '/tokens',
      'POST',
      { token: invite, name: '再利用', password: 'Member-password-2026' },
      400,
    )
    const memberCookie = await member('/login', 'POST', {
      email: invitedEmail,
      password: 'Member-password-2026',
    })
    const memberUser = await member('/me')
    await member(`/specs/${spec.id}`, 'GET', undefined, 403)
    await member('/admin/invite', 'POST', { email: 'blocked@example.test' }, 403)
    await admin(`/projects/${project.id}/members`, 'POST', { users: [memberUser.id] })
    await member(`/projects/${project.id}/members`, 'GET', undefined, 403)
    await member(`/projects/${project.id}/members`, 'POST', { users: [me.id] }, 403)
    await admin(`/projects/${project.id}/members/${memberUser.id}`, 'PUT', { manager: true })
    await member(`/projects/${project.id}/members`)
    await member(`/projects/${project.id}/members/${memberUser.id}`, 'PUT', { manager: false }, 400)
    await admin(`/projects/${project.id}/members/${memberUser.id}`, 'PUT', { manager: false })
    await member(`/projects/${project.id}/members`, 'GET', undefined, 403)
    await admin(`/projects/${project.id}/members/${memberUser.id}`, 'DELETE')
    await member(`/specs/${spec.id}`, 'GET', undefined, 403)
    await admin(`/projects/${project.id}/members`, 'POST', { users: [memberUser.id] })
    await member(`/specs/${spec.id}`)
    const anotherProject = await member('/projects', 'POST', { name: '別プロジェクト' })
    const anotherSpec = await member(`/projects/${anotherProject.id}/specs`, 'POST')
    await member(`/developments/${dev.id}/specs`, 'POST', { specs: [anotherSpec.id] }, 400)
    const newEmail = `changed-${suffix}@example.test`
    await member('/me', 'PUT', { name: '参加者（変更）', email: newEmail })
    assert.equal((await member('/me')).email, invitedEmail)
    const verify = lastToken('verify')
    await anonymous('/tokens', 'POST', { token: verify })
    assert.equal((await member('/me')).email, newEmail)
    await anonymous('/reset', 'POST', { email: newEmail })
    const reset = lastToken('reset')
    await anonymous('/tokens', 'POST', { token: reset, password: 'New-member-password-2026' })
    await member('/me', 'GET', undefined, 401)
    await member('/login', 'POST', { email: newEmail, password: 'New-member-password-2026' })
    await admin(`/admin/users/${me.id}`, 'POST', { admin: false }, 400)
    await admin(`/admin/users/${memberUser.id}`, 'POST', { delete: true }, 400)
    assert.ok(memberCookie.startsWith('session='))
  }
  await admin(`/admin/users/${me.id}`, 'POST', { admin: false }, 400)
  const avatarForm = new FormData()
  avatarForm.append('file', new Blob([image], { type: 'image/gif' }), 'avatar.gif')
  await admin('/me/avatar', 'POST', avatarForm)
  assert.equal((await admin(`/users/${me.id}/avatar`)).headers.get('content-type'), 'image/png')
  const page = await fetch(`${base}/projects/${project.id}`)
  assert.equal(page.status, 200)
  assert.ok(page.headers.get('content-security-policy').includes('wasm-unsafe-eval'))
  const beforeRename = await admin(`/specs/${spec.id}`)
  const beforeDevRename = await admin(`/developments/${dev.id}`)
  await admin(`/specs/${spec.id}`, 'PUT', { title: '改名した仕様書' })
  await admin(`/developments/${dev.id}`, 'PUT', { name: '改名した開発' })
  assert.equal((await admin(`/specs/${spec.id}`)).updated, beforeRename.updated)
  assert.equal((await admin(`/developments/${dev.id}`)).updated, beforeDevRename.updated)
  const references = await admin(`/specs/${spec.id}/references`)
  assert.equal(references[0].name, '改名した開発')
  const blocked = await admin(`/specs/${spec.id}`, 'DELETE', undefined, 409)
  assert.equal(blocked.developments[0].name, '改名した開発')
  const removable = await admin(`/projects/${project.id}/specs`, 'POST')
  await admin(`/developments/${dev.id}/specs`, 'POST', { specs: [removable.id] })
  await admin(`/developments/${dev.id}/specs/${removable.id}`, 'DELETE')
  await admin(`/specs/${removable.id}`)
  await admin(`/specs/${removable.id}`, 'DELETE')
  await admin(`/specs/${removable.id}`, 'GET', undefined, 404)
  await admin(`/developments/${dev.id}/specs/${spec.id}`, 'DELETE', undefined, 409)
  await admin(`/developments/${dev.id}`, 'DELETE')
  await admin(`/specs/${spec.id}`)
  assert.deepEqual(await admin(`/specs/${spec.id}/references`), [])
  await admin('/logout', 'POST')
  await admin('/me', 'GET', undefined, 401)
  const freshCookie = await admin('/login', 'POST', { email: adminEmail, password: adminPassword })
  await collaborative(freshCookie, spec.id)
  await first.wait(first.isClosed)
  await second.wait(second.isClosed)
  console.log(
    'PASS: 認証・Origin・共同編集（同時変更含む）・永続化・履歴集約・文字作者情報・カーソル共有・実装開始/完了・開始時仕様の保持・反映間diff・HTTP MCP・ワーカー認証/失効・レビュー/添付・ホームの待機レビュー・画像・改名と日時維持・参照元表示・参照解除・削除・管理者保護・SPA配信',
  )
  console.log(
    skipMail
      ? 'SKIP: SMTP依存の公開登録・招待・メール変更・リセット・追加ユーザの権限操作'
      : 'PASS: 招待・メンバー権限・メール変更・リセット（公開登録は有効時に検証、ローカルSMTP）',
  )
} finally {
  for (const socket of sockets) socket.terminate()
  smtp.close()
}
