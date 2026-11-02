<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import { api, run, date, PRESENCE_POLL_MS, type ReviewSummary } from '../api'
import { usePageBreadcrumbs } from '../navigation'
import ReviewForm from '../components/ReviewForm.vue'
import { workflowStatusClass } from '../workflow'
interface Review extends ReviewSummary {
  development_id: string
  development_name: string
  project_id: string
  project_name: string
  body: string
  implementation_status: 'in_progress' | 'completed'
  comments: {
    id: string
    body: string
    decision: 'approved' | 'changes_requested'
    created: number
    user_name: string
  }[]
  attachments: { id: string; name: string; comment_id: string | null }[]
}
const route = useRoute(),
  item = ref<Review>()
const requestFiles = computed(
  () => item.value?.attachments.filter((file) => !file.comment_id) || [],
)
usePageBreadcrumbs(() =>
  item.value
    ? [
        { label: item.value.project_name, to: `/projects/${item.value.project_id}` },
        { label: item.value.development_name, to: `/developments/${item.value.development_id}` },
        { label: '実装', to: `/implementations/${item.value.implementation_id}` },
        { label: 'レビュー' },
      ]
    : [],
)
function render(body: string) {
  return DOMPurify.sanitize(marked.parse(body, { async: false }) as string)
}
async function load() {
  item.value = await api(`/reviews/${route.params.id}`)
}
let timer: ReturnType<typeof setInterval>
onMounted(async () => {
  await run(load)
  timer = setInterval(() => run(load), PRESENCE_POLL_MS)
})
onUnmounted(() => clearInterval(timer))
</script>
<template>
  <main class="workflow-page">
    <p v-if="!item" class="empty">読み込み中…</p>
    <template v-else>
      <div class="page-heading">
        <div class="review-heading">
          <h1>
            {{ item.title }}
            <span class="review-by"
              >by <strong>{{ item.created_by }}</strong></span
            >
          </h1>
          <strong class="review-issued-at">{{ date(item.created) }}</strong>
        </div>
        <span class="workflow-status" :class="workflowStatusClass(item.status)">{{
          item.status === 'open' ? 'オープン' : 'クローズ'
        }}</span>
      </div>
      <article class="markdown-preview review-body" v-html="render(item.body)"></article>
      <ul class="workflow-list">
        <li v-for="file in requestFiles" :key="file.id">
          <a :href="`/api/review-files/${file.id}`">{{ file.name }}</a>
        </li>
      </ul>
      <section v-for="comment in item.comments" :key="comment.id" class="workflow-section">
        <h2>{{ comment.decision === 'approved' ? '承認' : '差し戻し' }}</h2>
        <p>{{ comment.user_name }} · {{ date(comment.created) }}</p>
        <article class="markdown-preview review-body" v-html="render(comment.body)"></article>
        <ul class="workflow-list">
          <li
            v-for="file in item.attachments.filter((file) => file.comment_id === comment.id)"
            :key="file.id"
          >
            <a :href="`/api/review-files/${file.id}`">{{ file.name }}</a>
          </li>
        </ul>
      </section>
      <section
        v-if="item.status === 'open' && item.implementation_status === 'in_progress'"
        class="workflow-section"
      >
        <h2>レビューに回答</h2>
        <ReviewForm :request="item.id" @saved="load" />
      </section>
      <p v-else-if="!item.comments.length" class="muted">実装の完了によりクローズしました。</p>
    </template>
  </main>
</template>
