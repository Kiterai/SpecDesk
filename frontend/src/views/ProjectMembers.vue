<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, ApiError, run, user, PRESENCE_POLL_MS, type ProjectMember, type User } from '../api'
import { usePageBreadcrumbs } from '../navigation'
import ProjectMemberSidebar from '../components/ProjectMembers.vue'
import ManagerIcon from '../components/ManagerIcon.vue'
import Modal from '../components/Modal.vue'
const route = useRoute()
const pid = String(route.params.id)
const project = ref<{
  id: string
  name: string
  members: ProjectMember[]
  can_manage_members: true
}>()
const loading = ref(true),
  busy = ref(false),
  unavailable = ref(''),
  adding = ref(false)
const candidates = ref<User[]>([]),
  selected = ref<string[]>([])
const confirmation = ref<{ member: ProjectMember; action: 'grant' | 'revoke' | 'remove' }>()
usePageBreadcrumbs(() =>
  project.value
    ? [{ label: project.value.name, to: `/projects/${pid}` }, { label: 'メンバー管理' }]
    : [{ label: 'メンバー管理' }],
)
function deny(error: unknown) {
  if (error instanceof ApiError && [401, 403, 404].includes(error.status)) {
    project.value = undefined
    adding.value = false
    confirmation.value = undefined
    unavailable.value = 'メンバー管理画面は管理メンバーのみ利用できます。'
  }
}
async function load() {
  try {
    project.value = {
      ...(await api<{ id: string; name: string; members: ProjectMember[] }>(
        `/projects/${pid}/members`,
      )),
      can_manage_members: true,
    }
    unavailable.value = ''
  } catch (error) {
    deny(error)
    throw error
  }
}
let timer: ReturnType<typeof setInterval>
onMounted(async () => {
  await run(load)
  loading.value = false
  timer = setInterval(() => {
    if (!busy.value && project.value) void run(load)
  }, PRESENCE_POLL_MS)
})
onUnmounted(() => clearInterval(timer))
async function action(task: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  await run(async () => {
    try {
      await task()
    } catch (error) {
      deny(error)
      throw error
    }
  })
  busy.value = false
}
async function openAdd() {
  await action(async () => {
    await load()
    candidates.value = await api('/users')
    selected.value = []
    adding.value = true
  })
}
async function add() {
  await action(async () => {
    await api(`/projects/${pid}/members`, 'POST', { users: selected.value })
    adding.value = false
    await load()
  })
}
async function manage() {
  if (!confirmation.value) return
  const { member, action: operation } = confirmation.value
  await action(async () => {
    await api(
      `/projects/${pid}/members/${member.id}`,
      operation === 'remove' ? 'DELETE' : 'PUT',
      operation === 'remove' ? undefined : { manager: operation === 'grant' },
    )
    confirmation.value = undefined
    await load()
  })
}
</script>
<template>
  <div class="workspace">
    <aside class="sidebar">
      <template v-if="project"
        ><div class="project-name">{{ project.name }}</div>
        <ProjectMemberSidebar :project="project"
      /></template>
    </aside>
    <main class="main-content">
      <h1>メンバー管理</h1>
      <p v-if="loading" role="status">読み込み中…</p>
      <p v-else-if="!project" role="alert">
        {{ unavailable || 'メンバー情報を取得できませんでした。' }}
      </p>
      <template v-else>
        <div class="section-heading">
          <h2>
            メンバー一覧 <span class="count">{{ project.members.length }}</span>
          </h2>
          <button :disabled="busy" @click="openAdd">メンバーを追加</button>
        </div>
        <ul class="managed-members">
          <li v-for="member in project.members" :key="member.id">
            <img :src="`/api/users/${member.id}/avatar`" alt="" />
            <div class="member-identity">
              <strong :title="member.name">{{ member.name }}</strong
              ><small :title="member.account_id">{{ member.account_id }}</small>
            </div>
            <span class="member-role"
              ><ManagerIcon v-if="member.manager" />{{
                member.manager ? '管理メンバー' : '一般メンバー'
              }}</span
            >
            <span v-if="member.id === user?.id" class="badge">自分</span>
            <div v-else class="member-actions">
              <button
                class="secondary"
                :disabled="busy"
                @click="confirmation = { member, action: member.manager ? 'revoke' : 'grant' }"
              >
                {{ member.manager ? '管理権限を剥奪' : '管理権限を付与' }}</button
              ><button
                class="danger-button"
                :disabled="busy"
                @click="confirmation = { member, action: 'remove' }"
              >
                脱退させる
              </button>
            </div>
          </li>
        </ul>
      </template>
    </main>
  </div>
  <Modal v-if="adding && project" title="メンバーを追加" @close="!busy && (adding = false)">
    <form @submit.prevent="add">
      <label
        v-for="candidate in candidates.filter((u) => !project!.members.some((m) => m.id === u.id))"
        :key="candidate.id"
        class="user-option"
        ><input v-model="selected" type="checkbox" :value="candidate.id" :disabled="busy" /><img
          :src="`/api/users/${candidate.id}/avatar`"
          alt=""
        /><span
          >{{ candidate.name }}<small>{{ candidate.account_id }}</small></span
        ></label
      >
      <p
        v-if="!candidates.some((u) => !project!.members.some((m) => m.id === u.id))"
        class="empty compact"
      >
        追加できるユーザはいません。
      </p>
      <button class="full" :disabled="busy || !selected.length">選択したユーザを追加</button>
    </form>
  </Modal>
  <Modal
    v-if="confirmation && project"
    :title="confirmation.action === 'remove' ? 'メンバーを脱退させる' : '管理権限を変更'"
    @close="!busy && (confirmation = undefined)"
  >
    <p>
      「{{ confirmation.member.name }}」（{{ confirmation.member.account_id }}）{{
        confirmation.action === 'remove'
          ? 'をこのプロジェクトから脱退させます。'
          : confirmation.action === 'grant'
            ? 'に管理権限を付与します。'
            : 'の管理権限を剥奪します。'
      }}
    </p>
    <button
      class="full"
      :class="{ 'danger-button': confirmation.action !== 'grant' }"
      :disabled="busy"
      @click="manage"
    >
      {{ confirmation.action === 'remove' ? '脱退させる' : '変更する' }}
    </button>
  </Modal>
</template>
