<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, user, run, MAX_ACCOUNT_ID_LENGTH, ACCOUNT_ID_PATTERN, type User } from '../api'
import Modal from '../components/Modal.vue'
import { usePageBreadcrumbs } from '../navigation'
const route = useRoute(),
  router = useRouter(),
  isAdmin = computed(() => route.path === '/admin')
usePageBreadcrumbs(() => [{ label: isAdmin.value ? 'システム管理' : 'ユーザ設定' }])
const name = ref(user.value?.name || ''),
  accountId = ref(user.value?.account_id || ''),
  confirmId = ref(false),
  email = ref(user.value?.email || ''),
  password = ref(''),
  confirmation = ref(''),
  inviteEmail = ref(''),
  users = ref<User[]>([]),
  busy = ref(false),
  result = ref(''),
  toDelete = ref<User>(),
  avatarVersion = ref(0)
onMounted(() => {
  if (isAdmin.value) run(load)
})
async function load() {
  users.value = await api('/admin/users')
}
async function action(task: () => Promise<unknown>) {
  if (busy.value) return
  busy.value = true
  result.value = ''
  await run(task)
  busy.value = false
}
async function save(confirmed = false) {
  if (accountId.value !== user.value?.account_id && !confirmed) {
    confirmId.value = true
    return
  }
  await action(async () => {
    if (password.value !== confirmation.value) throw new Error('確認用パスワードが一致しません')
    const response = await api('/me', 'PUT', {
      name: name.value,
      account_id: accountId.value,
      confirm_account_id_change: confirmed,
      email: email.value,
      password: password.value,
    })
    result.value = response.email_pending
      ? '保存しました。新しいメールアドレスに確認メールを送信しました（15分間有効）。'
      : '設定を保存しました。'
    if (password.value) {
      user.value = null
      await router.push('/login')
    } else user.value = await api('/me')
    password.value = ''
    confirmation.value = ''
    confirmId.value = false
  })
}
async function upload(event: Event) {
  const file = (event.target as HTMLInputElement).files?.[0]
  if (!file) return
  await action(async () => {
    const form = new FormData()
    form.append('file', file)
    await api('/me/avatar', 'POST', form)
    avatarVersion.value++
    result.value = 'アイコンを更新しました。'
  })
}
async function invite() {
  await action(async () => {
    await api('/admin/invite', 'POST', { email: inviteEmail.value })
    result.value = '招待メールを送信しました（48時間有効）。'
    inviteEmail.value = ''
  })
}
async function manage(u: User, remove = false) {
  await action(async () => {
    await api(`/admin/users/${u.id}`, 'POST', remove ? { delete: true } : { admin: !u.admin })
    toDelete.value = undefined
    await load()
  })
}
</script>
<template>
  <main class="account-page">
    <h1>{{ isAdmin ? 'システム管理' : 'ユーザ設定' }}</h1>
    <p v-if="result" class="success" role="status">{{ result }}</p>
    <template v-if="!isAdmin"
      ><section class="settings-panel">
        <h2>プロフィール</h2>
        <div class="avatar-upload">
          <img
            :src="`/api/users/${user?.id}/avatar?v=${avatarVersion}`"
            alt="現在のアイコン"
          /><label
            >アイコンを変更<input
              type="file"
              accept="image/png,image/jpeg,image/gif,image/webp"
              :disabled="busy"
              @change="upload"
            /><small>正方形の128 × 128pxに自動調整します。</small></label
          >
        </div>
        <form @submit.prevent="save()">
          <label
            >表示名<input v-model="name" required maxlength="100" autocomplete="nickname" /></label
          ><label
            >ID<input
              v-model="accountId"
              required
              :maxlength="MAX_ACCOUNT_ID_LENGTH"
              :pattern="ACCOUNT_ID_PATTERN"
              autocomplete="username"
              autocapitalize="none"
              :spellcheck="false"
            /><small
              >英数字・アンダーバーが使えます。大文字・小文字を区別せず一意です。変更時は確認が必要です。</small
            ></label
          ><label
            >メールアドレス<input
              v-model="email"
              required
              type="email"
              autocomplete="email"
            /><small>変更時は新しいアドレスでの確認が必要です。</small></label
          >
          <h3>パスワードを変更</h3>
          <label
            >新しいパスワード<input
              v-model="password"
              type="password"
              minlength="12"
              maxlength="256"
              autocomplete="new-password"
              placeholder="変更しない場合は空欄"
            /><small>12文字以上。変更するとすべての端末で再ログインが必要です。</small></label
          ><label
            >新しいパスワード（確認）<input
              v-model="confirmation"
              type="password"
              autocomplete="new-password" /></label
          ><button :disabled="busy">設定を保存</button>
        </form>
      </section></template
    ><template v-else
      ><section class="settings-panel">
        <h2>ユーザを招待</h2>
        <form class="invite-form" @submit.prevent="invite">
          <label
            >メールアドレス<input
              v-model="inviteEmail"
              type="email"
              required
              placeholder="member@example.com" /></label
          ><button :disabled="busy">招待を送信 →</button>
        </form>
      </section>
      <section class="settings-panel">
        <h2>
          既存ユーザ <span class="count">{{ users.length }}</span>
        </h2>
        <div class="admin-user" v-for="u in users" :key="u.id">
          <img :src="`/api/users/${u.id}/avatar`" alt="" />
          <div>
            <strong>{{ u.name }} <span v-if="u.id === user?.id" class="badge">自分</span></strong
            ><small>{{ u.account_id }}</small
            ><small>{{ u.email }}</small>
          </div>
          <span class="badge">{{ u.admin ? '管理者' : '一般ユーザ' }}</span
          ><button class="secondary" :disabled="busy || u.id === user?.id" @click="manage(u)">
            {{ u.admin ? '管理者権限を剥奪' : '管理者にする' }}</button
          ><button
            class="text-button removed"
            :disabled="busy || u.id === user?.id"
            @click="toDelete = u"
          >
            削除
          </button>
        </div>
      </section></template
    >
  </main>
  <Modal v-if="confirmId" title="IDを変更" @close="!busy && (confirmId = false)">
    <p>
      IDを「{{ user?.account_id }}」から「{{
        accountId
      }}」に変更します。他のメンバーがあなたを識別するIDが変わります。続けますか？
    </p>
    <button class="full" :disabled="busy" @click="save(true)">IDを変更して保存</button>
    <button class="secondary full" :disabled="busy" @click="confirmId = false">キャンセル</button>
  </Modal>
  <Modal v-if="toDelete" title="ユーザを削除" @close="toDelete = undefined"
    ><p>{{ toDelete.name }} さんを削除します。元に戻せません。続けますか？</p>
    <button class="danger-button full" :disabled="busy" @click="manage(toDelete!, true)">
      ユーザを削除する
    </button></Modal
  >
</template>
