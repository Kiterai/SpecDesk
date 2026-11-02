<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from 'vue'
import { useRoute, onBeforeRouteLeave } from 'vue-router'
import { EditorView } from '@codemirror/view'
import { EditorState, Transaction } from '@codemirror/state'
import { basicSetup } from 'codemirror'
import { markdown } from '@codemirror/lang-markdown'
import { LoroDoc } from 'loro-crdt/browser'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import { diffLines } from 'diff'
import { api, ApiError, run, date, notice, RECONNECT_MS, MAX_NAME_LENGTH, type User } from '../api'
import Modal from '../components/Modal.vue'
import { projectBreadcrumbs, usePageBreadcrumbs } from '../navigation'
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
}
const route = useRoute(),
  sid = String(route.params.id)
const title = ref(''),
  projectId = ref(''),
  projectName = ref(''),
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
    ? projectBreadcrumbs({ id: projectId.value, name: projectName.value }, '仕様', title.value)
    : [],
)
const rendered = computed(() =>
  DOMPurify.sanitize(marked.parse(body.value, { async: false }) as string),
)
const changes = computed(() =>
  selected.value ? diffLines(selected.value.previous_body, selected.value.body) : [],
)
const counts = (r: Revision) => {
  const diff = diffLines(r.previous_body, r.body)
  return {
    added: diff.filter((d) => d.added).reduce((n, d) => n + (d.count || 0), 0),
    removed: diff.filter((d) => d.removed).reduce((n, d) => n + (d.count || 0), 0),
  }
}
const doc = new LoroDoc(),
  text = doc.getText('content'),
  outstanding = new Set<string>()
let view: EditorView | undefined,
  socket: WebSocket | undefined,
  retry: ReturnType<typeof setTimeout>,
  disposed = false,
  applying = false,
  unsubscribe: (() => void) | undefined
const encode = (bytes: Uint8Array) => {
  let s = ''
  for (const byte of bytes) s += String.fromCharCode(byte)
  return btoa(s)
}
const decode = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0))
function send(data: Uint8Array) {
  const encoded = encode(data)
  if (socket?.readyState === WebSocket.OPEN && connected.value) {
    outstanding.add(encoded)
    pending.value = outstanding.size
    socket.send(JSON.stringify({ data: encoded }))
  } else pending.value = Math.max(1, pending.value)
}
function renderRemote() {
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
      if (message.type === 'sync') {
        doc.import(decode(message.data))
        renderRemote()
        outstanding.delete(message.data)
        pending.value = outstanding.size
        if (!initialized) {
          initialized = true
          connected.value = true
          ready.value = true
          view?.dispatch({ effects: editable.reconfigure(EditorView.editable.of(true)) })
          outstanding.clear()
          send(doc.export({ mode: 'snapshot' }))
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
    assets.value = s.assets
    view = new EditorView({
      parent: editorHost.value,
      state: EditorState.create({
        extensions: [
          basicSetup,
          markdown(),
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
              text.update(body.value)
              doc.commit()
            }
          }),
          EditorView.domEventHandlers({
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
    unsubscribe = doc.subscribeLocalUpdates((bytes) => send(bytes))
    connect()
  })
  window.addEventListener('beforeunload', beforeUnload)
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
  disposed = true
  clearTimeout(retry)
  socket?.close()
  unsubscribe?.()
  view?.destroy()
  doc.free()
  window.removeEventListener('beforeunload', beforeUnload)
})
async function saveTitle() {
  titleEditing.value = false
  await run(async () => {
    await api(`/specs/${sid}`, 'PUT', { title: title.value })
  })
}
function openImagePicker() {
  fileInput.value?.click()
  contextMenu.value = undefined
}
async function upload(file: File) {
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
          :disabled="!!unavailable"
          @click="titleEditing = true"
        >
          {{ title || '読み込み中…' }} <small>✎</small>
        </button>
      </div>
      <div class="editor-actions">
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
        ><button class="secondary" @click="openHistory">◷ 編集履歴</button>
      </div>
    </div>
    <div class="editor-toolbar">
      <span>Markdown エディタ <small>共同編集・自動保存</small></span>
      <div>
        <button class="ghost" @click="fileInput?.click()" :disabled="!ready">＋ 画像を追加</button
        ><button class="secondary" @click="preview = !preview">
          {{ preview ? 'プレビューを閉じる' : 'プレビューを表示' }}
        </button>
      </div>
    </div>
    <div class="editor-panes" :class="{ single: !preview }">
      <div ref="editorHost" class="editor-host"></div>
      <article v-if="preview" class="markdown-preview">
        <span class="preview-label">プレビュー</span>
        <div v-html="rendered"></div>
      </article>
    </div>
    <section class="attachments">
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
  <Modal v-if="historyOpen" title="編集履歴" wide @close="historyOpen = false"
    ><div class="history-layout">
      <nav class="history-list">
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
      <div class="history-diff">
        <h3 v-if="selected">{{ selected.title }}</h3>
        <pre
          v-for="(change, index) in changes"
          :key="index"
          :class="{ 'diff-added': change.added, 'diff-removed': change.removed }"
          >{{ change.value }}</pre>
      </div>
    </div></Modal
  >
  <Modal v-if="deleteAsset" title="画像を削除" @close="deleteAsset = undefined"
    ><p>「{{ deleteAsset.name }}」を削除しますか？仕様書に貼り付けた画像も表示されなくなります。</p>
    <button class="danger-button full" @click="removeAsset">削除する</button></Modal
  >
</template>
