<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  api,
  run,
  date,
  PAGE_SIZE,
  PRESENCE_POLL_MS,
  type Project,
  type Development,
  type User,
  type Spec,
} from '../api'
import Modal from '../components/Modal.vue'
import Pager from '../components/Pager.vue'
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
</script>
<template>
  <div class="workspace">
    <aside class="sidebar">
      <RouterLink to="/" class="sidebar-home">⌂ <span>ホーム</span></RouterLink
      ><template v-if="project"
        ><span class="eyebrow">PROJECT</span
        ><RouterLink :to="`/projects/${project.id}`" class="project-name">{{
          project.name
        }}</RouterLink>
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
      ><template v-else
        ><span class="eyebrow">YOUR WORKSPACE</span>
        <h2>チームの仕様を<br />ここから。</h2>
        <p class="muted">プロジェクトごとに仕様書と開発をまとめて管理できます。</p>
        <button class="full" @click="openProjectDialog">＋ プロジェクト作成</button></template
      >
      <div class="sidebar-tip">
        <span>↗</span>
        <p>仕様の変更を見逃さず、<br />次の開発につなげましょう。</p>
      </div>
    </aside>
    <main class="main-content">
      <p v-if="loading" class="empty">読み込み中…</p>
      <template v-else-if="!project"
        ><span class="eyebrow">OVERVIEW</span>
        <div class="page-heading">
          <div>
            <h1>プロジェクト</h1>
            <p class="muted">チームのアイデアと仕様が集まる場所。</p>
          </div>
          <span class="pill">{{ projects.length }} プロジェクト</span>
        </div>
        <div class="card-grid">
          <RouterLink
            v-for="(p, index) in projects"
            :key="p.id"
            :to="`/projects/${p.id}`"
            class="project-card"
            ><span class="folder-icon">▱</span
            ><span class="eyebrow">PROJECT {{ String(index + 1).padStart(2, '0') }}</span>
            <h2>{{ p.name }}</h2>
            <span class="card-link">プロジェクトを開く <b>↗</b></span></RouterLink
          ><button class="new-card" @click="openProjectDialog">
            <span>＋</span>新しいプロジェクト
          </button>
        </div>
        <div v-if="!projects.length" class="empty">
          <h3>最初のプロジェクトを作りましょう</h3>
          <p>仕様書と開発をまとめて、チームで共有できます。</p>
        </div></template
      >
      <template v-else-if="isNew"
        ><RouterLink class="breadcrumb" :to="`/projects/${project.id}`"
          >{{ project.name }} / 開発</RouterLink
        >
        <h1>新しい開発をはじめる</h1>
        <p class="muted">開発の名前を決めて、参照する仕様書を選びましょう。</p>
        <form @submit.prevent="createDev">
          <label class="dev-name"
            >開発名<input v-model="name" required maxlength="100" placeholder="例：v1.0 リリース"
          /></label>
          <div class="section-heading">
            <h2>
              仕様書を選択 <span class="count">{{ selected.length }}</span>
            </h2>
          </div>
          <div class="card-grid">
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
          <p v-if="!filtered.length" class="empty">先にプロジェクトで仕様書を作成してください。</p>
          <Pager v-model="specPage" :count="filtered.length" />
          <div class="action-bar">
            <span>{{ selected.length }} 件の仕様書を選択中</span
            ><button :disabled="!selected.length || busy">新規開発を開始 →</button>
          </div>
        </form></template
      >
      <template v-else
        ><RouterLink v-if="development" class="breadcrumb" :to="`/projects/${project.id}`"
          >{{ project.name }} / 開発</RouterLink
        ><span v-else class="eyebrow">PROJECT WORKSPACE</span>
        <div class="page-heading">
          <div>
            <h1>{{ development?.name || project.name }}</h1>
            <p class="muted">
              {{
                development
                  ? '仕様の変更を確認し、開発への反映状況を管理します。'
                  : '仕様を育てて、チームの開発につなげましょう。'
              }}
            </p>
          </div>
          <span class="pill"
            ><span class="status-dot"></span
            >{{ development ? '進行中の開発' : 'チームワークスペース' }}</span
          >
        </div>
        <section>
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
          <div class="card-grid">
            <RouterLink
              v-for="s in shownSpecs"
              :key="s.id"
              :to="`/specs/${s.id}`"
              class="spec-card"
              :class="{ stale: development && stale(s) }"
              ><div class="card-top">
                <span class="document-icon">≡</span
                ><span v-if="development" class="badge" :class="{ danger: stale(s) }">{{
                  stale(s) ? '変更あり・未反映' : '反映済み'
                }}</span
                ><span v-else class="eyebrow">MARKDOWN</span>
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
            {{
              search
                ? '一致する仕様書はありません。'
                : 'まだ仕様書がありません。＋ボタンから追加できます。'
            }}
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
        <section v-else class="developments-section">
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
          <div class="card-grid">
            <RouterLink
              v-for="d in shownDevs"
              :key="d.id"
              :to="`/developments/${d.id}`"
              class="spec-card development-card"
              ><span class="eyebrow">↗ DEVELOPMENT</span>
              <h3>{{ d.name }}</h3>
              <small>更新 {{ date(d.updated) }}</small
              ><span class="card-link">反映状況を確認 <b>→</b></span></RouterLink
            >
          </div>
          <p v-if="!project.developments.length" class="empty compact">
            開発を追加して、仕様の反映状況を管理しましょう。
          </p>
          <Pager v-model="devPage" :count="project.developments.length" /></section
      ></template>
    </main>
  </div>
  <Modal v-if="modal === 'project'" title="プロジェクトを作成" @close="modal = ''"
    ><form @submit.prevent="createProject">
      <label
        >プロジェクト名<input
          v-model="name"
          required
          maxlength="100"
          placeholder="例：チームの新しいサービス" /></label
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
      <div class="card-grid">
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
</template>
