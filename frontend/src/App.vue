<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { user, notice, api, run } from './api'
const menu = ref(false)
const router = useRouter()
async function logout() {
  await run(async () => {
    await api('/logout', 'POST')
    user.value = null
    menu.value = false
    await router.push('/login')
  })
}
</script>
<template>
  <header class="app-header">
    <RouterLink to="/" class="brand"
      ><span class="brand-mark">S<span>↗</span></span
      ><strong>SpecDesk</strong><span class="brand-note">仕様を、ひとつの場所に。</span></RouterLink
    >
    <div v-if="user" class="user-menu">
      <button class="profile ghost" @click="menu = !menu" :aria-expanded="menu">
        <img :src="`/api/users/${user.id}/avatar`" alt="" /><span>{{ user.name }}</span
        ><span>⌄</span>
      </button>
      <nav v-if="menu" class="dropdown">
        <RouterLink to="/" @click="menu = false">ホーム</RouterLink
        ><RouterLink to="/settings" @click="menu = false">ユーザ設定</RouterLink
        ><RouterLink v-if="user.admin" to="/admin" @click="menu = false">システム管理</RouterLink
        ><button @click="logout">ログアウト</button>
      </nav>
    </div>
    <span v-else class="muted">チームで育てる仕様書</span>
  </header>
  <div v-if="notice" role="alert" class="notice">
    <span>{{ notice }}</span
    ><button class="ghost" @click="notice = ''" aria-label="通知を閉じる">×</button>
  </div>
  <RouterView :key="$route.fullPath" />
  <footer class="app-footer">SpecDesk <span>仕様と開発を、つなぐ。</span></footer>
</template>
