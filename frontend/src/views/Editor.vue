<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from 'vue'
import { useRoute, onBeforeRouteLeave } from 'vue-router'
import { EditorView } from '@codemirror/view'
import { EditorSelection, EditorState, Transaction } from '@codemirror/state'
import { basicSetup } from 'codemirror'
import { markdown } from '@codemirror/lang-markdown'
import { Cursor, LoroDoc } from 'loro-crdt/browser'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import { diffLines } from 'diff'
import { api, ApiError, run, date, notice, RECONNECT_MS, MAX_NAME_LENGTH, type User } from '../api'
import Modal from '../components/Modal.vue'
import { projectBreadcrumbs, usePageBreadcrumbs } from '../navigation'
import {
  AuthorshipIndex,
  CURSOR_HEARTBEAT_MS,
  CURSOR_SEND_MS,
  decodeBytes,
  encodeBytes,
  type HistoryPatch,
  type RemoteCursor,
} from '../collaboration-model'
import { editorCollaboration, refreshCollaboration } from '../editor-collaboration'
import { historyDiffLines } from '../history-diff'
import NumberedDiff from '../components/NumberedDiff.vue'
interface Asset {
  id: string
  name: string
}
interface Revision {
  id: string
  user_name: string
  title: string
  body: string
  previous_body: string
  updated: number
  started?: number
  changed_chars?: number
  patches?: HistoryPatch[]
}
const route = useRoute(),
  sid = String(route.params.id)
const title = ref(''),
  projectId = ref(''),
  projectName = ref(''),
  developmentId = ref<string>(),
  readOnly = ref(false),
  unavailable = ref(''),
  titleEditing = ref(false),
  body = ref(''),
  assets = ref<Asset[]>([]),
  editors = ref<User[]>([]),
  connected = ref(false),
  ready = ref(false),
  pending = ref(0),
  preview = ref(true),
  historyOpen = ref(false),
  revisions = ref<Revision[]>([]),
  selected = ref<Revision>(),
  deleteAsset = ref<Asset>(),
  contextMenu = ref<{ x: number; y: number }>()
const editorHost = ref<HTMLElement>(),
  fileInput = ref<HTMLInputElement>()
usePageBreadcrumbs(() =>
  projectId.value
    ? developmentId.value
      ? [
          ...projectBreadcrumbs({ id: projectId.value, name: projectName.value }, '開発'),
          { label: '暫定仕様書', to: `/developments/${developmentId.value}` },
          { label: title.value },
        ]
      : projectBreadcrumbs({ id: projectId.value, name: projectName.value }, '仕様', title.value)
    : [],
)
const rendered = computed(() =>
  DOMPurify.sanitize(marked.parse(body.value, { async: false }) as string),
)
const changes = computed(() => (selected.value ? historyDiffLines(selected.value) : []))
const counts = (r: Revision) => {
  if (r.patches) {
    const added = new Set<string>(),
      removed = new Set<string>()
    for (const patch of r.patches) {
      const parts = diffLines(patch.removed, patch.inserted)
      const additions = parts.filter((p) => p.added).reduce((n, p) => n + (p.count || 0), 0)
      const deletions = parts.filter((p) => p.removed).reduce((n, p) => n + (p.count || 0), 0)
      for (let row = 0; row < additions; row++) added.add(`${patch.line_key}:${row}`)
      for (let row = 0; row < deletions; row++) removed.add(`${patch.line_key}:${row}`)
    }
    return { added: added.size, removed: removed.size }
  }
  const diff = diffLines(r.previous_body, r.body)
  return {
    added: diff.filter((d) => d.added).reduce((n, d) => n + (d.count || 0), 0),
    removed: diff.filter((d) => d.removed).reduce((n, d) => n + (d.count || 0), 0),
  }
}
const doc = new LoroDoc(),
  text = doc.getText('content'),
  outstanding = new Set<string>()
const authorship = new AuthorshipIndex()
let remoteCursors: RemoteCursor[] = [],
  clientId = '',
  lastCursor = ''
let cursorTimer: ReturnType<typeof setTimeout> | undefined,
  cursorHeartbeat: ReturnType<typeof setInterval> | undefined
let view: EditorView | undefined,
  socket: WebSocket | undefined,
  retry: ReturnType<typeof setTimeout>,
  disposed = false,
  applying = false,
  unsubscribe: (() => void) | undefined
function refreshDecorations() {
  queueMicrotask(() => {
    if (!disposed && view) view.dispatch({ effects: refreshCollaboration.of(null) })
  })
}
function hideCursor() {
  if (cursorTimer) clearTimeout(cursorTimer)
  cursorTimer = undefined
  if (lastCursor && connected.value && socket?.readyState === WebSocket.OPEN)
    socket.send(JSON.stringify({ type: 'cursor', anchor: null, head: null }))
  lastCursor = ''
}
function sendCursor(force = false) {
  if (readOnly.value) return
  if (!view?.hasFocus || document.visibilityState === 'hidden') {
    hideCursor()
    return
  }
  if (!connected.value || !ready.value || socket?.readyState !== WebSocket.OPEN) return
  const selection = view.state.selection.main
  const anchor = text.getCursor(selection.anchor, 0),
    head = text.getCursor(selection.head, 0)
  try {
    if (!anchor || !head) return
    const payload = JSON.stringify({
      type: 'cursor',
      anchor: encodeBytes(anchor.encode()),
      head: encodeBytes(head.encode()),
    })
    if (force || payload !== lastCursor) socket.send(payload)
    lastCursor = payload
  } finally {
    anchor?.free()
    head?.free()
  }
}
function queueCursor() {
  if (disposed || cursorTimer) return
  cursorTimer = setTimeout(() => {
    cursorTimer = undefined
    if (!disposed) sendCursor()
  }, CURSOR_SEND_MS)
}
function visibilityChanged() {
  if (document.visibilityState === 'hidden') hideCursor()
  else queueCursor()
}
function send(data: Uint8Array) {
  if (readOnly.value) return
  const encoded = encodeBytes(data)
  if (socket?.readyState === WebSocket.OPEN && connected.value) {
    outstanding.add(encoded)
    pending.value = outstanding.size
    socket.send(JSON.stringify({ data: encoded }))
  } else pending.value = Math.max(1, pending.value)
}
function renderRemote(selection?: EditorSelection) {
  const value = text.toString()
  body.value = value
  if (view && view.state.doc.toString() !== value) {
    applying = true
    const old = view.state.doc.toString()
    let start = 0,
      endOld = old.length,
      endNew = value.length
    while (start < endOld && start < endNew && old[start] === value[start]) start++
    while (endOld > start && endNew > start && old[endOld - 1] === value[endNew - 1]) {
      endOld--
      endNew--
    }
    view.dispatch({
      changes: { from: start, to: endOld, insert: value.slice(start, endNew) },
      ...(selection ? { selection } : {}),
      annotations: Transaction.addToHistory.of(false),
    })
    applying = false
  }
}
function connect() {
  if (disposed) return
  const ws = new WebSocket(
    `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/specs/${sid}/ws`,
  )
  socket = ws
  let initialized = false
  ws.onmessage = (event) => {
    try {
      const message = JSON.parse(event.data)
      if (message.type === 'access' && readOnly.value !== message.read_only) {
        readOnly.value = message.read_only
        pending.value = 0
        window.location.reload()
        return
      }
      if (message.type === 'hello') clientId = message.client_id
      else if (message.type === 'cursors') {
        remoteCursors = message.cursors
        refreshDecorations()
      } else if (message.type === 'sync') {
        authorship.merge(message.authorship || [], !!message.authorship_full)
        const saved =
          ready.value && view
            ? view.state.selection.ranges.map((range) => ({
                anchor: text.getCursor(range.anchor, 0),
                head: text.getCursor(range.head, 0),
              }))
            : []
        const mainIndex = view?.state.selection.mainIndex || 0
        try {
          doc.import(decodeBytes(message.data))
          const ranges = saved.map((range) => {
            const resolve = (cursor?: Cursor) => {
              if (!cursor) return undefined
              const position = doc.getCursorPos(cursor)
              position?.update?.free()
              return position?.offset
            }
            const anchor = resolve(range.anchor),
              head = resolve(range.head)
            return anchor === undefined || head === undefined
              ? undefined
              : EditorSelection.range(anchor, head)
          })
          renderRemote(
            ranges.length && ranges.every((range) => !!range)
              ? EditorSelection.create(
                  ranges as ReturnType<typeof EditorSelection.range>[],
                  mainIndex,
                )
              : undefined,
          )
        } finally {
          for (const range of saved) {
            range.anchor?.free()
            range.head?.free()
          }
        }
        refreshDecorations()
        outstanding.delete(message.data)
        pending.value = outstanding.size
        if (!initialized) {
          initialized = true
          connected.value = true
          ready.value = true
          view?.dispatch({ effects: editable.reconfigure(EditorView.editable.of(true)) })
          outstanding.clear()
          send(doc.export({ mode: 'snapshot' }))
          queueCursor()
        }
      } else if (message.type === 'presence') editors.value = message.users
      else if (message.type === 'title') title.value = message.title
      else if (message.type === 'error') {
        notice.value = message.message
        pending.value = Math.max(1, pending.value)
      }
    } catch {
      notice.value = '共同編集データを読み込めませんでした'
      ws.close()
    }
  }
  ws.onclose = async () => {
    connected.value = false
    editors.value = []
    remoteCursors = []
    lastCursor = ''
    refreshDecorations()
    if (disposed || unavailable.value) return
    try {
      await api(`/specs/${sid}`)
    } catch (error) {
      if (error instanceof ApiError && [403, 404].includes(error.status)) {
        unavailable.value = error.message
        ready.value = false
        view?.dispatch({ effects: editable.reconfigure(EditorView.editable.of(false)) })
        return
      }
    }
    if (!disposed) retry = setTimeout(connect, RECONNECT_MS)
  }
}
import { Compartment } from '@codemirror/state'
const editable = new Compartment()
onMounted(async () => {
  await run(async () => {
    const s = await api(`/specs/${sid}`)
    title.value = s.title
    projectId.value = s.project_id
    projectName.value = s.project_name
    developmentId.value = s.development_id || undefined
    readOnly.value = !!s.read_only
    assets.value = s.assets
    view = new EditorView({
      parent: editorHost.value,
      state: EditorState.create({
        extensions: [
          basicSetup,
          EditorState.readOnly.of(readOnly.value),
          EditorView.editable.of(!readOnly.value),
          markdown(),
          editorCollaboration(
            doc,
            authorship,
            () => remoteCursors,
            () => clientId,
          ),
          editable.of(EditorView.editable.of(false)),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({
            role: 'textbox',
            'aria-label': '仕様書本文',
            'aria-multiline': 'true',
          }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged && !applying) {
              body.value = update.state.doc.toString()
              const edits: { from: number; to: number; inserted: string }[] = []
              update.changes.iterChanges((from, to, _newFrom, _newTo, inserted) => {
                edits.push({ from, to, inserted: inserted.toString() })
              })
              for (const edit of edits.reverse())
                text.splice(edit.from, edit.to - edit.from, edit.inserted)
              doc.commit()
              refreshDecorations()
            }
            if (update.selectionSet || update.docChanged) queueCursor()
          }),
          EditorView.domEventHandlers({
            focus: () => {
              queueCursor()
              return false
            },
            blur: () => {
              hideCursor()
              return false
            },
            paste: (event) => {
              const file = [...(event.clipboardData?.files || [])].find((f) =>
                f.type.startsWith('image/'),
              )
              if (file) {
                event.preventDefault()
                upload(file)
                return true
              }
              return false
            },
            contextmenu: (event) => {
              event.preventDefault()
              contextMenu.value = {
                x: Math.min(event.clientX, window.innerWidth - 190),
                y: Math.min(event.clientY, window.innerHeight - 80),
              }
              return true
            },
          }),
        ],
      }),
    })
    unsubscribe = doc.subscribeLocalUpdates((bytes) => {
      send(bytes)
      refreshDecorations()
    })
    connect()
    cursorHeartbeat = setInterval(() => sendCursor(true), CURSOR_HEARTBEAT_MS)
  })
  window.addEventListener('beforeunload', beforeUnload)
  window.addEventListener('blur', hideCursor)
  window.addEventListener('focus', queueCursor)
  document.addEventListener('visibilitychange', visibilityChanged)
})
function beforeUnload(e: BeforeUnloadEvent) {
  if (pending.value) e.preventDefault()
}
onBeforeRouteLeave(
  () =>
    !pending.value ||
    window.confirm('未保存の変更があります。移動すると失われる可能性があります。移動しますか？'),
)
onBeforeUnmount(() => {
  hideCursor()
  disposed = true
  clearTimeout(retry)
  clearInterval(cursorHeartbeat)
  socket?.close()
  unsubscribe?.()
  view?.destroy()
  doc.free()
  window.removeEventListener('beforeunload', beforeUnload)
  window.removeEventListener('blur', hideCursor)
  window.removeEventListener('focus', queueCursor)
  document.removeEventListener('visibilitychange', visibilityChanged)
})
async function saveTitle() {
  if (readOnly.value) return
  titleEditing.value = false
  await run(async () => {
    await api(`/specs/${sid}`, 'PUT', { title: title.value })
  })
}
function openImagePicker() {
  if (readOnly.value) return
  fileInput.value?.click()
  contextMenu.value = undefined
}
async function upload(file: File) {
  if (readOnly.value) return
  contextMenu.value = undefined
  await run(async () => {
    if (!ready.value) throw new Error('共同編集の接続をお待ちください')
    const form = new FormData()
    form.append('file', file)
    const asset = await api(`/specs/${sid}/assets`, 'POST', form)
    assets.value.push(asset)
    const label = file.name.replace(/[\[\]\\\r\n]/g, '')
    view?.dispatch(view.state.replaceSelection(`\n![${label}](${asset.url})\n`))
    view?.focus()
  })
}
async function removeAsset() {
  if (readOnly.value) return
  await run(async () => {
    await api(`/assets/${deleteAsset.value!.id}`, 'DELETE')
    assets.value = assets.value.filter((a) => a.id !== deleteAsset.value!.id)
    deleteAsset.value = undefined
  })
}
async function openHistory() {
  await run(async () => {
    revisions.value = await api(`/specs/${sid}/history`)
    selected.value = revisions.value[0]
    historyOpen.value = true
  })
}
</script>
<template>
  <main class="editor-page" @click="contextMenu = undefined">
    <div class="editor-heading">
      <div class="editor-title">
        <input
          v-if="titleEditing"
          v-model="title"
          @keydown.enter="saveTitle"
          @blur="saveTitle"
          :maxlength="MAX_NAME_LENGTH"
          aria-label="仕様書タイトル"
        /><button
          v-else
          class="title-button"
          :disabled="!!unavailable || readOnly"
          @click="titleEditing = true"
        >
          {{ title || '読み込み中…' }} <small v-if="!readOnly">✎</small>
        </button>
      </div>
      <div v-if="!readOnly" class="editor-actions">
        <div class="avatar-stack">
          <img
            v-for="u in editors"
            :key="u.id"
            :src="`/api/users/${u.id}/avatar`"
            :title="u.name"
            :alt="u.name"
          />
        </div>
        <span class="save-status"
          ><span class="status-dot" :class="{ offline: !connected }"></span
          >{{
            unavailable || (!connected ? '再接続を待機中' : pending ? '保存中…' : 'すべて保存済み')
          }}</span
        >
        <div class="editor-action-buttons">
          <button class="secondary" @click="openHistory">◷ 編集履歴</button>
          <button class="secondary" @click="preview = !preview">
            {{ preview ? 'プレビューを閉じる' : 'プレビューを表示' }}
          </button>
        </div>
      </div>
    </div>
    <div class="editor-panes" :class="{ single: !preview || readOnly }">
      <div v-show="!readOnly" ref="editorHost" class="editor-host"></div>
      <article v-if="preview || readOnly" class="markdown-preview">
        <span class="preview-label">プレビュー</span>
        <div v-html="rendered"></div>
      </article>
    </div>
    <section v-if="!readOnly" class="attachments">
      <div class="section-heading">
        <h3>
          添付ファイル <span class="count">{{ assets.length }}</span>
        </h3>
        <span class="muted">画像は貼り付け・右クリックでも追加できます</span>
      </div>
      <div class="asset-grid">
        <div class="asset" v-for="asset in assets" :key="asset.id">
          <a :href="`/api/assets/${asset.id}`" target="_blank" rel="noopener"
            ><img :src="`/api/assets/${asset.id}`" alt="" /><span>{{ asset.name }}</span></a
          ><button class="ghost" @click="deleteAsset = asset" :aria-label="`${asset.name}を削除`">
            ×
          </button>
        </div>
      </div>
      <p v-if="!assets.length" class="muted">アップロードされた画像はありません。</p>
    </section>
    <input
      ref="fileInput"
      class="hidden"
      type="file"
      accept="image/png,image/jpeg,image/gif,image/webp"
      @change="
        ($event.target as HTMLInputElement).files?.[0] &&
        upload(($event.target as HTMLInputElement).files![0]!)
      "
    />
  </main>
  <div
    v-if="contextMenu"
    class="context-menu"
    :style="{ left: `${contextMenu.x}px`, top: `${contextMenu.y}px` }"
  >
    <button class="ghost" @click="openImagePicker">＋ 画像を追加</button>
  </div>
  <Modal
    v-if="historyOpen"
    title="編集履歴"
    wide
    panel-class="history-modal"
    @close="historyOpen = false"
    ><div class="history-layout">
      <nav class="history-list" aria-label="変更履歴一覧" tabindex="0">
        <button
          v-for="r in revisions"
          :key="r.id"
          class="history-item"
          :class="{ active: selected?.id === r.id }"
          @click="selected = r"
        >
          <strong>{{ date(r.updated) }}</strong
          ><span>{{ r.user_name }} · {{ r.title }}</span
          ><small
            ><b class="added">+{{ counts(r).added }}</b>
            <b class="removed">−{{ counts(r).removed }}</b></small
          >
        </button>
        <p v-if="!revisions.length" class="muted">まだ編集履歴がありません。</p>
      </nav>
      <div class="history-diff" role="region" aria-label="変更diff" tabindex="0">
        <h3 v-if="selected">{{ selected.title }}</h3>
        <NumberedDiff :lines="changes" />
      </div></div
  ></Modal>
  <Modal v-if="deleteAsset" title="画像を削除" @close="deleteAsset = undefined"
    ><p>「{{ deleteAsset.name }}」を削除しますか？仕様書に貼り付けた画像も表示されなくなります。</p>
    <button class="danger-button full" @click="removeAsset">削除する</button></Modal
  >
</template>
