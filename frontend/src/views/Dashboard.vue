<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  api,
  run,
  date,
  PAGE_SIZE,
  PRESENCE_POLL_MS,
  MAX_NAME_LENGTH,
  ApiError,
  type Project,
  type Development,
  type User,
  type Spec,
} from '../api'
import Modal from '../components/Modal.vue'
import Pager from '../components/Pager.vue'
import ContextMenu from '../components/ContextMenu.vue'
import { projectBreadcrumbs, usePageBreadcrumbs } from '../navigation'
const route = useRoute(),
  router = useRouter()
const projects = ref<Project[]>([]),
  project = ref<Project>(),
  development = ref<Development>(),
  loading = ref(true),
  busy = ref(false)
const search = ref(''),
  name = ref(''),
  modal = ref(''),
  allUsers = ref<User[]>([]),
  selected = ref<string[]>([]),
  selectedUsers = ref<string[]>([])
const specPage = ref(1),
  devPage = ref(1),
  pickerPage = ref(1),
  presence = ref<Record<string, User[]>>({})
const isNew = computed(() => route.path.endsWith('/new-development'))
type Target = { kind: 'spec' | 'development' | 'reference'; id: string; name: string }
const target = ref<Target>(),
  newName = ref(''),
  operationError = ref(''),
  referencing = ref<{ id: string; name: string }[]>([]),
  checkingReferences = ref(false)
const context = ref<{ x: number; y: number; target: Target }>()
const contextItems = computed(() => {
  const item = context.value?.target
  if (!item) return []
  return item.kind === 'reference'
    ? [{ label: '参照を削除', danger: true, run: () => openDelete(item) }]
    : [
        { label: '名前を変更', run: () => openRename(item) },
        { label: '削除', danger: true, run: () => openDelete(item) },
      ]
})
const lastReference = computed(
  () => target.value?.kind === 'reference' && (development.value?.specs.length || 0) <= 1,
)
const deleteBlocked = computed(
  () =>
    checkingReferences.value ||
    referencing.value.length > 0 ||
    lastReference.value ||
    !!operationError.value,
)
usePageBreadcrumbs(() =>
  !project.value
    ? route.path === '/'
      ? [{ label: 'プロジェクト一覧' }]
      : []
    : projectBreadcrumbs(
        project.value,
        development.value || isNew.value ? '開発' : undefined,
        development.value?.name || (isNew.value ? '新規開発' : undefined),
      ),
)
const filtered = computed(() =>
  (project.value?.specs || []).filter((s) =>
    s.title.toLowerCase().includes(search.value.toLowerCase()),
  ),
)
const shownSpecs = computed(() =>
  (development.value?.specs || filtered.value).slice(
    (specPage.value - 1) * PAGE_SIZE,
    specPage.value * PAGE_SIZE,
  ),
)
const pickerSpecs = computed(() =>
  (project.value?.specs || []).filter((s) => !development.value?.specs.some((d) => d.id === s.id)),
)
const pagedPicker = computed(() =>
  pickerSpecs.value.slice((pickerPage.value - 1) * PAGE_SIZE, pickerPage.value * PAGE_SIZE),
)
const shownDevs = computed(
  () =>
    project.value?.developments.slice((devPage.value - 1) * PAGE_SIZE, devPage.value * PAGE_SIZE) ||
    [],
)
watch(search, () => (specPage.value = 1))
watch(
  () => development.value?.specs.length ?? filtered.value.length,
  (count) => {
    specPage.value = Math.min(specPage.value, Math.max(1, Math.ceil(count / PAGE_SIZE)))
  },
)
watch(
  () => project.value?.developments.length || 0,
  (count) => {
    devPage.value = Math.min(devPage.value, Math.max(1, Math.ceil(count / PAGE_SIZE)))
  },
)
function stale(spec: Spec) {
  return spec.applied == null || spec.updated > spec.applied
}
async function load() {
  if (route.params.development) {
    development.value = await api(`/developments/${route.params.development}`)
    project.value = await api(`/projects/${development.value!.project_id}`)
  } else if (route.params.id) project.value = await api(`/projects/${route.params.id}`)
  else projects.value = await api('/projects')
}
async function poll() {
  if (project.value && !isNew.value) {
    await run(async () => {
      presence.value = await api(`/projects/${project.value!.id}/presence`)
      if (development.value) development.value = await api(`/developments/${development.value.id}`)
      else project.value = await api(`/projects/${project.value!.id}`)
    })
  }
}
let timer: ReturnType<typeof setInterval>
onMounted(async () => {
  await run(load)
  loading.value = false
  await nextTick()
  if (route.hash) document.getElementById(route.hash.slice(1))?.scrollIntoView()
  await poll()
  timer = setInterval(poll, PRESENCE_POLL_MS)
})
onUnmounted(() => clearInterval(timer))
async function action(task: () => Promise<unknown>) {
  if (busy.value) return
  busy.value = true
  await run(task)
  busy.value = false
}
async function createProject() {
  await action(async () => {
    const p = await api('/projects', 'POST', { name: name.value })
    await router.push(`/projects/${p.id}`)
  })
}
function openProjectDialog() {
  modal.value = 'project'
  name.value = ''
}
async function createSpec() {
  await action(async () => {
    const s = await api(`/projects/${project.value!.id}/specs`, 'POST')
    await router.push(`/specs/${s.id}`)
  })
}
async function createDev() {
  await action(async () => {
    const d = await api(`/projects/${project.value!.id}/developments`, 'POST', {
      name: name.value,
      specs: selected.value,
    })
    await router.push(`/developments/${d.id}`)
  })
}
async function openMembers() {
  await run(async () => {
    allUsers.value = await api('/users')
    selectedUsers.value = []
    modal.value = 'members'
  })
}
async function saveMembers() {
  await action(async () => {
    await api(`/projects/${project.value!.id}/members`, 'POST', { users: selectedUsers.value })
    modal.value = ''
    await load()
  })
}
async function addSpecs() {
  await action(async () => {
    await api(`/developments/${development.value!.id}/specs`, 'POST', { specs: selected.value })
    modal.value = ''
    await load()
  })
}
async function apply() {
  await action(async () => {
    await api(`/developments/${development.value!.id}/apply`, 'POST')
    modal.value = ''
    await load()
  })
}
function openContext(event: MouseEvent, item: Target) {
  context.value = { x: event.clientX, y: event.clientY, target: item }
}
function openKeyboardContext(event: KeyboardEvent, item: Target) {
  if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return
  event.preventDefault()
  const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect()
  context.value = { x: bounds.left, y: bounds.bottom, target: item }
}
function openRename(item: Target) {
  target.value = item
  newName.value = item.name
  operationError.value = ''
  modal.value = 'rename'
}
async function openDelete(item: Target) {
  target.value = item
  referencing.value = []
  operationError.value = ''
  checkingReferences.value = item.kind === 'spec'
  modal.value = 'delete'
  if (item.kind === 'spec') {
    try {
      const references = await api<{ id: string; name: string }[]>(`/specs/${item.id}/references`)
      if (target.value?.id === item.id && target.value.kind === item.kind)
        referencing.value = references
    } catch (error) {
      if (target.value?.id === item.id)
        operationError.value = error instanceof Error ? error.message : '参照情報を取得できません'
    } finally {
      if (target.value?.id === item.id) checkingReferences.value = false
    }
  }
}
async function renameTarget() {
  if (!target.value || busy.value) return
  busy.value = true
  operationError.value = ''
  try {
    const item = target.value
    await api(
      item.kind === 'spec' ? `/specs/${item.id}` : `/developments/${item.id}`,
      'PUT',
      item.kind === 'spec' ? { title: newName.value } : { name: newName.value },
    )
    modal.value = ''
    await load()
  } catch (error) {
    operationError.value = error instanceof Error ? error.message : '名前を変更できません'
  } finally {
    busy.value = false
  }
}
async function deleteTarget() {
  if (!target.value || busy.value || deleteBlocked.value) return
  busy.value = true
  try {
    const item = target.value
    const path =
      item.kind === 'reference'
        ? `/developments/${development.value!.id}/specs/${item.id}`
        : item.kind === 'spec'
          ? `/specs/${item.id}`
          : `/developments/${item.id}`
    await api(path, 'DELETE')
    modal.value = ''
    await load()
  } catch (error) {
    operationError.value = error instanceof Error ? error.message : '削除できません'
    if (error instanceof ApiError && error.data.developments)
      referencing.value = error.data.developments
  } finally {
    busy.value = false
  }
}
</script>
<template>
  <div class="workspace">
    <aside class="sidebar">
      <template v-if="project"
        ><div class="project-name">{{ project.name }}</div>
        <div class="project-stats">
          <div>
            <b>{{ project.specs.length }}</b
            ><span>仕様書</span>
          </div>
          <div>
            <b>{{ project.developments.length }}</b
            ><span>開発</span>
          </div>
        </div>
        <div class="section-heading">
          <h3>メンバー</h3>
          <span class="count">{{ project.members.length }}</span>
        </div>
        <ul class="member-list">
          <li v-for="member in project.members" :key="member.id">
            <img :src="`/api/users/${member.id}/avatar`" alt="" /><span>{{ member.name }}</span>
          </li>
        </ul>
        <button class="secondary full" @click="openMembers">＋ メンバーを追加</button></template
      ><template v-else>
        <button class="full" @click="openProjectDialog">＋ プロジェクト作成</button></template
      >
    </aside>
    <main class="main-content">
      <p v-if="loading" class="empty">読み込み中…</p>
      <template v-else-if="!project">
        <div class="page-heading">
          <div>
            <h1>プロジェクト</h1>
          </div>
          <span class="pill">{{ projects.length }} プロジェクト</span>
        </div>
        <div class="card-grid">
          <RouterLink
            v-for="p in projects"
            :key="p.id"
            :to="`/projects/${p.id}`"
            class="project-card"
            ><span class="folder-icon">▱</span>
            <h2>{{ p.name }}</h2>
            <span class="card-link">プロジェクトを開く <b>↗</b></span></RouterLink
          ><button class="new-card" @click="openProjectDialog">
            <span>＋</span>新しいプロジェクト
          </button>
        </div>
        <p v-if="!projects.length" class="empty">プロジェクトはありません。</p></template
      >
      <template v-else-if="isNew">
        <h1>新規開発</h1>
        <form @submit.prevent="createDev">
          <label class="dev-name"
            >開発名<input v-model="name" required maxlength="100" placeholder="例：v1.0 リリース"
          /></label>
          <div class="section-heading">
            <h2>
              仕様書を選択 <span class="count">{{ selected.length }}</span>
            </h2>
          </div>
          <div class="card-grid compact-grid">
            <label
              v-for="s in filtered.slice((specPage - 1) * PAGE_SIZE, specPage * PAGE_SIZE)"
              :key="s.id"
              class="select-card"
              :class="{ selected: selected.includes(s.id) }"
              ><input type="checkbox" :value="s.id" v-model="selected" /><strong>{{
                s.title
              }}</strong
              ><small>{{ date(s.updated) }}</small></label
            >
          </div>
          <p v-if="!filtered.length" class="empty">選択できる仕様書はありません。</p>
          <Pager v-model="specPage" :count="filtered.length" />
          <div class="action-bar">
            <span>{{ selected.length }} 件の仕様書を選択中</span
            ><button :disabled="!selected.length || busy">新規開発を開始 →</button>
          </div>
        </form></template
      >
      <template v-else>
        <div class="page-heading">
          <div class="heading-with-action">
            <h1>{{ development?.name || project.name }}</h1>
            <button
              v-if="development"
              class="secondary"
              :disabled="busy"
              @click="
                openRename({ kind: 'development', id: development.id, name: development.name })
              "
            >
              名前を変更
            </button>
          </div>
          <span v-if="development" class="pill"><span class="status-dot"></span>進行中の開発</span>
        </div>
        <section id="specifications">
          <div class="section-heading">
            <h2>
              仕様書一覧
              <span class="count">{{ development?.specs.length ?? project.specs.length }}</span>
            </h2>
            <div class="toolbar">
              <input
                v-if="!development"
                v-model="search"
                type="search"
                placeholder="仕様書を検索…"
                aria-label="仕様書を検索"
              /><button
                class="square"
                :disabled="busy"
                aria-label="仕様書を追加"
                @click="
                  development
                    ? ((selected = []), (pickerPage = 1), (modal = 'specs'))
                    : createSpec()
                "
              >
                ＋
              </button>
            </div>
          </div>
          <div class="card-grid compact-grid">
            <RouterLink
              v-for="s in shownSpecs"
              :key="s.id"
              :to="`/specs/${s.id}`"
              class="spec-card"
              :class="{ stale: development && stale(s) }"
              @contextmenu.prevent.stop="
                openContext($event, {
                  kind: development ? 'reference' : 'spec',
                  id: s.id,
                  name: s.title,
                })
              "
              @keydown="
                openKeyboardContext($event, {
                  kind: development ? 'reference' : 'spec',
                  id: s.id,
                  name: s.title,
                })
              "
              ><div v-if="development" class="card-top">
                <span class="badge" :class="{ danger: stale(s) }">{{
                  stale(s) ? '変更あり・未反映' : '反映済み'
                }}</span>
              </div>
              <h3>{{ s.title }}</h3>
              <small>更新 {{ date(s.updated) }}</small
              ><small v-if="development">最終反映 {{ date(s.applied) }}</small>
              <div v-else class="editors">
                <span v-for="u in presence[s.id] || []" :key="u.id" :title="u.name"
                  ><img :src="`/api/users/${u.id}/avatar`" alt="" />{{ u.name }}</span
                ><span v-if="presence[s.id]?.length" class="editing-label">編集中</span
                ><span v-else class="muted">仕様書を開く <b>↗</b></span>
              </div></RouterLink
            >
          </div>
          <p v-if="!shownSpecs.length" class="empty">
            {{ search ? '一致する仕様書はありません。' : '仕様書はありません。' }}
          </p>
          <Pager v-model="specPage" :count="development?.specs.length ?? filtered.length" />
        </section>
        <div v-if="development" class="action-bar">
          <p>
            未反映 <strong>{{ development.specs.filter(stale).length }}</strong> 件
            <small>※実際の実装完了後に反映済みにしてください。</small>
          </p>
          <button :disabled="busy" @click="modal = 'apply'">✓ 仕様の適用</button>
        </div>
        <section v-else id="developments" class="developments-section">
          <div class="section-heading">
            <h2>
              開発一覧 <span class="count">{{ project.developments.length }}</span>
            </h2>
            <RouterLink
              class="button square secondary"
              :to="`/projects/${project.id}/new-development`"
              aria-label="開発を追加"
              >＋</RouterLink
            >
          </div>
          <div class="card-grid compact-grid">
            <RouterLink
              v-for="d in shownDevs"
              :key="d.id"
              :to="`/developments/${d.id}`"
              class="spec-card development-card"
              @contextmenu.prevent.stop="
                openContext($event, { kind: 'development', id: d.id, name: d.name })
              "
              @keydown="
                openKeyboardContext($event, { kind: 'development', id: d.id, name: d.name })
              "
            >
              <h3>{{ d.name }}</h3>
              <small>更新 {{ date(d.updated) }}</small
              ><span class="card-link">反映状況を確認 <b>→</b></span></RouterLink
            >
          </div>
          <p v-if="!project.developments.length" class="empty compact">開発はありません。</p>
          <Pager v-model="devPage" :count="project.developments.length" /></section
      ></template>
    </main>
  </div>
  <Modal v-if="modal === 'project'" title="プロジェクトを作成" @close="modal = ''"
    ><form @submit.prevent="createProject">
      <label>プロジェクト名<input v-model="name" required maxlength="100" /></label
      ><button :disabled="busy" class="full">作成する →</button>
    </form></Modal
  >
  <Modal v-if="modal === 'members'" title="メンバーを追加" @close="modal = ''"
    ><form @submit.prevent="saveMembers">
      <label
        class="user-option"
        v-for="u in allUsers.filter((u) => !project!.members.some((m) => m.id === u.id))"
        :key="u.id"
        ><input type="checkbox" v-model="selectedUsers" :value="u.id" /><img
          :src="`/api/users/${u.id}/avatar`"
          alt=""
        /><span
          >{{ u.name }}<small>{{ u.email }}</small></span
        ></label
      ><button class="full" :disabled="busy || !selectedUsers.length">選択したユーザを追加</button>
    </form></Modal
  >
  <Modal v-if="modal === 'specs'" title="開発に仕様書を追加" wide @close="modal = ''"
    ><form @submit.prevent="addSpecs">
      <div class="card-grid compact-grid">
        <label v-for="s in pagedPicker" :key="s.id" class="select-card"
          ><input type="checkbox" :value="s.id" v-model="selected" /><strong>{{ s.title }}</strong
          ><small>{{ date(s.updated) }}</small></label
        >
      </div>
      <p v-if="!pickerSpecs.length" class="empty">すべての仕様書が追加済みです。</p>
      <Pager v-model="pickerPage" :count="pickerSpecs.length" /><button
        class="full"
        :disabled="busy || !selected.length"
      >
        {{ selected.length }} 件を追加
      </button>
    </form></Modal
  >
  <Modal v-if="modal === 'apply'" title="仕様を反映済みにする" @close="modal = ''"
    ><p>
      この開発のすべての仕様書について、現在のバージョンを反映済みとして記録します。実際の開発への反映は完了していますか？
    </p>
    <button class="full" :disabled="busy" @click="apply">反映済みとして記録</button></Modal
  >
  <ContextMenu
    v-if="context"
    :key="`${context.target.kind}:${context.target.id}:${context.x}:${context.y}`"
    :x="context.x"
    :y="context.y"
    :items="contextItems"
    @close="context = undefined"
  />
  <Modal v-if="modal === 'rename' && target" title="名前を変更" @close="!busy && (modal = '')">
    <form @submit.prevent="renameTarget">
      <label
        >新しい名前<input v-model="newName" :maxlength="MAX_NAME_LENGTH" required :disabled="busy"
      /></label>
      <p v-if="operationError" class="removed" role="alert">{{ operationError }}</p>
      <div class="modal-actions">
        <button type="button" class="secondary" :disabled="busy" @click="modal = ''">
          キャンセル</button
        ><button :disabled="busy || !newName.trim()">OK</button>
      </div>
    </form>
  </Modal>
  <Modal
    v-if="modal === 'delete' && target"
    :title="target.kind === 'reference' ? '参照を削除' : '削除の確認'"
    @close="!busy && (modal = '')"
  >
    <p v-if="target.kind === 'reference'">
      「{{ target.name }}」への参照を削除します。仕様書本体は削除されません。
    </p>
    <p v-else-if="target.kind === 'development'">
      開発「{{ target.name }}」を削除します。仕様書本体は削除されません。
    </p>
    <p v-else>仕様書「{{ target.name }}」と編集履歴・添付画像を削除します。元に戻せません。</p>
    <p v-if="checkingReferences" role="status">参照情報を確認中…</p>
    <template v-if="referencing.length"
      ><p class="removed">次の開発から参照されているため削除できません。</p>
      <ul class="reference-list">
        <li v-for="item in referencing" :key="item.id">
          <RouterLink :to="`/developments/${item.id}`">{{ item.name }}</RouterLink>
        </li>
      </ul></template
    >
    <p v-if="lastReference" class="removed" role="alert">
      開発には仕様書が1個以上必要です。最後の参照は削除できません。
    </p>
    <p v-if="operationError" class="removed" role="alert">{{ operationError }}</p>
    <div class="modal-actions">
      <button class="secondary" :disabled="busy" @click="modal = ''">キャンセル</button
      ><button class="danger-button" :disabled="busy || deleteBlocked" @click="deleteTarget">
        OK
      </button>
    </div>
  </Modal>
</template>
