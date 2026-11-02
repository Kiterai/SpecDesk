<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import {
  api,
  run,
  date,
  PRESENCE_POLL_MS,
  type ImplementationSummary,
  type ReviewSummary,
} from '../api'
import { usePageBreadcrumbs } from '../navigation'
import Modal from '../components/Modal.vue'
import ReviewForm from '../components/ReviewForm.vue'
interface Implementation extends ImplementationSummary {
  project_id: string
  project_name: string
  specs: { id: string; title: string; body: string; updated: number }[]
  assets: { id: string; name: string }[]
  reviews: ReviewSummary[]
}
const route = useRoute(),
  router = useRouter(),
  item = ref<Implementation>(),
  confirming = ref(false),
  busy = ref(false)
const waiting = computed(
  () => item.value?.reviews.filter((review) => review.status === 'open') || [],
)
usePageBreadcrumbs(() =>
  item.value
    ? [
        { label: item.value.project_name, to: `/projects/${item.value.project_id}` },
        { label: item.value.development_name, to: `/developments/${item.value.development_id}` },
        { label: '実装' },
      ]
    : [],
)
async function load() {
  item.value = await api(`/implementations/${route.params.id}`)
}
async function complete() {
  if (busy.value) return
  busy.value = true
  await run(async () => {
    await api(`/implementations/${route.params.id}/complete`, 'POST')
    confirming.value = false
    await load()
  })
  busy.value = false
}
function render(body: string) {
  const html = DOMPurify.sanitize(marked.parse(body, { async: false }) as string)
  const element = document.createElement('div')
  element.innerHTML = html
  for (const node of element.querySelectorAll('[src],[href]')) {
    for (const attr of ['src', 'href']) {
      const value = node.getAttribute(attr)
      const match = value?.match(/^\/api\/assets\/([a-zA-Z0-9-]+)$/)
      if (match)
        node.setAttribute(attr, `/api/implementations/${route.params.id}/assets/${match[1]}`)
    }
  }
  return element.innerHTML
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
        <h1>{{ item.development_name }}の実装</h1>
        <span class="pill">{{ item.status === 'in_progress' ? '進行中' : '完了' }}</span>
      </div>
      <p>開始 {{ date(item.started) }} · {{ item.started_by }}</p>
      <p v-if="item.completed">完了 {{ date(item.completed) }} · {{ item.completed_by }}</p>
      <button v-if="item.status === 'in_progress'" :disabled="busy" @click="confirming = true">
        実装を完了する
      </button>
      <section class="workflow-section">
        <h2>待機中のレビュー</h2>
        <ul class="workflow-list">
          <li v-for="review in waiting" :key="review.id">
            <RouterLink :to="`/reviews/${review.id}`">{{ review.title }}</RouterLink> ·
            {{ date(review.created) }}
          </li>
        </ul>
        <p v-if="!waiting.length" class="muted">待機中のレビューはありません。</p>
      </section>
      <section v-if="item.status === 'in_progress'" class="workflow-section">
        <h2>レビューを要求</h2>
        <ReviewForm :implementation="item.id" @saved="(id) => router.push(`/reviews/${id}`)" />
      </section>
      <section
        v-if="item.reviews.some((review) => review.status === 'closed')"
        class="workflow-section"
      >
        <h2>終了したレビュー</h2>
        <ul class="workflow-list">
          <li
            v-for="review in item.reviews.filter((review) => review.status === 'closed')"
            :key="review.id"
          >
            <RouterLink :to="`/reviews/${review.id}`">{{ review.title }}</RouterLink>
          </li>
        </ul>
      </section>
      <section class="workflow-section">
        <h2>開始時点の仕様書</h2>
        <details v-for="spec in item.specs" :key="spec.id" class="snapshot-spec">
          <summary>{{ spec.title }} · 更新 {{ date(spec.updated) }}</summary>
          <article class="markdown-preview" v-html="render(spec.body)"></article>
        </details>
        <ul class="workflow-list">
          <li v-for="asset in item.assets" :key="asset.id">
            <a
              :href="`/api/implementations/${item.id}/assets/${asset.id}`"
              target="_blank"
              rel="noopener"
              >{{ asset.name }}</a
            >
          </li>
        </ul>
      </section>
    </template>
    <Modal v-if="confirming" title="実装を完了" @close="!busy && (confirming = false)"
      ><p>この反映作業を完了にします。待機中のレビューリクエストもクローズします。</p>
      <div class="modal-actions">
        <button class="secondary" :disabled="busy" @click="confirming = false">キャンセル</button
        ><button :disabled="busy" @click="complete">完了する</button>
      </div></Modal
    >
  </main>
</template>
