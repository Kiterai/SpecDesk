<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, run, user, safeRedirect } from '../api'
const route = useRoute(),
  router = useRouter()
const email = ref(''),
  name = ref(''),
  password = ref(''),
  confirmation = ref(''),
  mode = ref(route.path.slice(1)),
  busy = ref(false),
  done = ref(''),
  validToken = ref(false),
  avatar = ref<File>()
const token = typeof route.query.token === 'string' ? route.query.token : ''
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
      login: 'おかえりなさい',
      forgot: 'パスワードをリセット',
      reset: '新しいパスワード',
      register: 'チームへようこそ',
      verify: 'メールアドレスを確認',
    })[mode.value] || 'ログイン',
)
onMounted(() => {
  if (token)
    run(async () => {
      const data = await api(`/tokens/${token}`)
      if (
        data.kind !==
        ({ register: 'invite', reset: 'reset', verify: 'email' } as Record<string, string>)[
          mode.value
        ]
      )
        throw new Error('このページでは使用できないリンクです')
      email.value = data.email
      validToken.value = true
    })
})
async function submit() {
  busy.value = true
  await run(async () => {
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
    await api('/tokens', 'POST', { token, name: name.value, password: password.value })
    done.value = '手続きが完了しました。ログインしてご利用ください。'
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
    <section class="auth-story">
      <span class="eyebrow">A SHARED SOURCE OF TRUTH</span>
      <h1>仕様がつながる。<br />開発が進む。</h1>
      <p>アイデアを言葉に。変更をチームに。<br />仕様書と開発のあいだを、もっとなめらかに。</p>
      <div class="story-diagram">
        <span>仕様書 <small>書く・共有する</small></span
        ><b>↗</b><span>開発 <small>確認する・反映する</small></span>
      </div>
      <span class="story-bottom">ひとつの仕様から、チームの次の一歩へ。</span>
    </section>
    <section class="auth-form">
      <span class="eyebrow">WORKSPACE ACCESS</span>
      <h2>{{ title }}</h2>
      <p class="muted">
        {{
          mode === 'login'
            ? 'アカウントにログインして、作業をはじめましょう。'
            : '安全にアカウントの手続きを進めます。'
        }}
      </p>
      <div v-if="done" class="success" role="status">
        {{ done }}<RouterLink class="button" to="/login">ログイン画面へ</RouterLink>
      </div>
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
        ><label v-if="!['forgot', 'verify'].includes(mode)"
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
            busy || (!!token && !validToken) || (mode !== 'login' && mode !== 'forgot' && !token)
          "
        >
          {{
            busy
              ? '処理中…'
              : mode === 'login'
                ? 'ログイン →'
                : mode === 'forgot'
                  ? 'リセット用メールを送信'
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
      <p class="auth-footnote">アカウントの作成には管理者からの招待が必要です。</p>
    </section>
  </main>
</template>
