<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { user, notice, api, run } from './api'
import { pageBreadcrumbs } from './navigation'
const menu = ref(false)
const router = useRouter()
const route = useRoute()
const breadcrumbs = computed(() =>
  pageBreadcrumbs.value?.path === route.fullPath ? pageBreadcrumbs.value.items : [],
)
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
      ><strong>SpecDesk</strong></RouterLink
    >
    <nav v-if="breadcrumbs.length" class="header-breadcrumbs" aria-label="パンくずリスト">
      <ol>
        <li v-for="(item, index) in breadcrumbs" :key="index">
          <RouterLink
            v-if="item.to && index < breadcrumbs.length - 1"
            :to="item.to"
            :title="item.label"
            >{{ item.label }}</RouterLink
          >
          <span
            v-else
            :title="item.label"
            :aria-current="index === breadcrumbs.length - 1 ? 'page' : undefined"
            >{{ item.label }}</span
          >
        </li>
      </ol>
    </nav>
    <div v-if="user" class="user-menu">
      <button class="profile ghost" @click="menu = !menu" :aria-expanded="menu">
        <img :src="`/api/users/${user.id}/avatar`" alt="" /><span>{{ user.name }}</span
        ><span>⌄</span>
      </button>
      <nav v-if="menu" class="dropdown">
        <RouterLink to="/settings" @click="menu = false">ユーザ設定</RouterLink
        ><RouterLink v-if="user.admin" to="/admin" @click="menu = false">システム管理</RouterLink
        ><button @click="logout">ログアウト</button>
      </nav>
    </div>
  </header>
  <div v-if="notice" role="alert" class="notice">
    <span>{{ notice }}</span
    ><button class="ghost" @click="notice = ''" aria-label="通知を閉じる">×</button>
  </div>
  <RouterView :key="$route.fullPath" />
</template>
