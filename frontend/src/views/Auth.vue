<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, run, user, safeRedirect, MAX_ACCOUNT_ID_LENGTH, ACCOUNT_ID_PATTERN } from '../api'
const route = useRoute(),
  router = useRouter()
const email = ref(''),
  name = ref(''),
  accountId = ref(''),
  password = ref(''),
  confirmation = ref(''),
  mode = ref(route.path.slice(1)),
  busy = ref(false),
  done = ref(''),
  validToken = ref(false),
  allowSignup = ref(false),
  configLoaded = ref(false),
  avatar = ref<File>()
const token = computed(() => (typeof route.query.token === 'string' ? route.query.token : ''))
const strength = computed(() =>
  Math.min(
    4,
    [
      password.value.length >= 12,
      /[a-z]/.test(password.value) && /[A-Z]/.test(password.value),
      /\d/.test(password.value),
      /[^a-zA-Z0-9]/.test(password.value),
    ].filter(Boolean).length,
  ),
)
const title = computed(
  () =>
    ({
      login: 'ログイン',
      forgot: 'パスワードをリセット',
      reset: '新しいパスワード',
      register: 'ユーザ登録',
      signup: 'アカウント登録',
      verify: 'メールアドレスを確認',
    })[mode.value] || 'ログイン',
)
async function loadToken() {
  validToken.value = false
  if (token.value)
    await run(async () => {
      const data = await api(`/tokens/${token.value}`)
      if (
        !(mode.value === 'register' && ['invite', 'signup'].includes(data.kind)) &&
        data.kind !==
          ({ register: 'invite', reset: 'reset', verify: 'email' } as Record<string, string>)[
            mode.value
          ]
      )
        throw new Error('このページでは使用できないリンクです')
      email.value = data.email
      validToken.value = true
    })
}
onMounted(async () => {
  await Promise.all([
    loadToken(),
    run(async () => {
      try {
        allowSignup.value = (await api('/auth/config')).allow_signup === true
      } finally {
        configLoaded.value = true
      }
    }),
  ])
})
watch(
  () => route.fullPath,
  () => {
    mode.value = route.path.slice(1)
    done.value = ''
    password.value = ''
    confirmation.value = ''
    void loadToken()
  },
)
async function submit() {
  busy.value = true
  await run(async () => {
    if (mode.value === 'signup') {
      if (!allowSignup.value) throw new Error('現在、公開登録は受け付けていません。')
      await api('/signup', 'POST', { email: email.value })
      done.value =
        '登録可能な場合、確認メールを送信しました（15分間有効）。メールのリンクから本登録を完了してください。'
      return
    }
    if (mode.value === 'forgot') {
      await api('/reset', 'POST', { email: email.value })
      done.value = '登録済みの場合、リセット用リンクを送信しました。受信箱をご確認ください。'
      return
    }
    if (mode.value === 'login') {
      await api('/login', 'POST', { email: email.value, password: password.value })
      user.value = await api('/me')
      await router.push(safeRedirect(route.query.next))
      return
    }
    if (mode.value !== 'verify' && password.value !== confirmation.value)
      throw new Error('確認用パスワードが一致しません')
    await api('/tokens', 'POST', {
      token: token.value,
      name: name.value,
      account_id: accountId.value,
      password: password.value,
    })
    done.value = '手続きが完了しました。'
    if (mode.value === 'register' && avatar.value) {
      await api('/login', 'POST', { email: email.value, password: password.value })
      const data = new FormData()
      data.append('file', avatar.value)
      await api('/me/avatar', 'POST', data)
      user.value = await api('/me')
    }
  })
  busy.value = false
}
</script>
<template>
  <main class="auth-layout">
    <section class="auth-form">
      <h1>{{ title }}</h1>
      <div v-if="done" class="success" role="status">
        {{ done }}<RouterLink class="button" to="/login">ログイン画面へ</RouterLink>
      </div>
      <p v-else-if="mode === 'signup' && !configLoaded" role="status">読み込み中…</p>
      <p v-else-if="mode === 'signup' && !allowSignup" role="alert">
        現在、公開登録は受け付けていません。
      </p>
      <form v-else @submit.prevent="submit">
        <label v-if="mode !== 'verify'"
          >メールアドレス<input
            v-model="email"
            type="email"
            autocomplete="email"
            required
            :readonly="!!token" /></label
        ><label v-if="mode === 'register'"
          >表示名<input v-model="name" autocomplete="nickname" required maxlength="100" /></label
        ><label v-if="mode === 'register'"
          >ID<input
            v-model="accountId"
            autocomplete="username"
            required
            :maxlength="MAX_ACCOUNT_ID_LENGTH"
            :pattern="ACCOUNT_ID_PATTERN"
            autocapitalize="none"
            :spellcheck="false"
          /><small
            >英数字・アンダーバーが使えます。大文字・小文字を区別せず、他のユーザと重複できません。</small
          ></label
        ><label v-if="!['forgot', 'verify', 'signup'].includes(mode)"
          >パスワード<input
            v-model="password"
            type="password"
            :autocomplete="mode === 'login' ? 'current-password' : 'new-password'"
            :minlength="mode === 'login' ? 1 : 12"
            maxlength="256"
            required /></label
        ><template v-if="['reset', 'register'].includes(mode)"
          ><meter min="0" max="4" :value="strength" aria-label="パスワード強度"></meter
          ><small class="muted">12文字以上。英大文字・小文字・数字・記号で強度が上がります。</small
          ><label
            >パスワード（確認）<input
              v-model="confirmation"
              type="password"
              autocomplete="new-password"
              required /></label></template
        ><label v-if="mode === 'register'"
          >アイコン（任意）<input
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            @change="avatar = ($event.target as HTMLInputElement).files?.[0]"
          /><small>未指定の場合はIdenticonを自動生成します。</small></label
        >
        <p v-if="mode === 'verify'">{{ email }} への変更を確定します。</p>
        <button
          class="full"
          :disabled="
            busy ||
            (!!token && !validToken) ||
            (!['login', 'forgot', 'signup'].includes(mode) && !token) ||
            (mode === 'signup' && !allowSignup)
          "
        >
          {{
            busy
              ? '処理中…'
              : mode === 'login'
                ? 'ログイン →'
                : mode === 'forgot'
                  ? 'リセット用メールを送信'
                  : mode === 'signup'
                    ? '確認メールを送信'
                    : '確認して完了'
          }}</button
        ><button v-if="mode === 'login'" type="button" class="text-button" @click="mode = 'forgot'">
          パスワードを忘れた場合</button
        ><button
          v-else-if="mode === 'forgot'"
          type="button"
          class="text-button"
          @click="mode = 'login'"
        >
          ログインに戻る
        </button>
      </form>
      <RouterLink v-if="mode === 'login' && allowSignup" class="button secondary full" to="/signup"
        >アカウントを登録</RouterLink
      >
      <RouterLink v-if="mode === 'signup'" class="text-button" to="/login"
        >ログインに戻る</RouterLink
      >
      <p v-if="configLoaded && !allowSignup" class="auth-footnote">
        アカウントの作成には管理者からの招待が必要です。
      </p>
    </section>
  </main>
</template>
