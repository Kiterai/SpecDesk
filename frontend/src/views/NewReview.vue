<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, run, type ImplementationSummary } from '../api'
import { implementationTitle } from '../workflow'
import { usePageBreadcrumbs } from '../navigation'
import ReviewForm from '../components/ReviewForm.vue'
interface Target extends ImplementationSummary {
  project_id: string
  project_name: string
}
const route = useRoute(),
  router = useRouter(),
  item = ref<Target>()
usePageBreadcrumbs(() =>
  item.value
    ? [
        { label: item.value.project_name, to: `/projects/${item.value.project_id}` },
        { label: item.value.development_name, to: `/developments/${item.value.development_id}` },
        { label: '実装', to: `/implementations/${item.value.id}` },
        { label: '新規レビューリクエスト' },
      ]
    : [],
)
onMounted(() =>
  run(async () => {
    item.value = await api(`/implementations/${route.params.id}`)
  }),
)
</script>
<template>
  <main class="workflow-page">
    <h1>新規レビューリクエスト</h1>
    <p v-if="!item" class="empty">読み込み中…</p>
    <template v-else>
      <p>
        <RouterLink :to="`/implementations/${item.id}`">{{
          implementationTitle(item.development_name, item.started)
        }}</RouterLink>
      </p>
      <ReviewForm
        v-if="item.status === 'in_progress'"
        :implementation="item.id"
        @saved="(id) => router.push(`/reviews/${id}`)"
      />
      <p v-else class="muted">完了した実装にはレビューを要求できません。</p>
    </template>
  </main>
</template>
