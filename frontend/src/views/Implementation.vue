<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import {
  api,
  run,
  date,
  PRESENCE_POLL_MS,
  type ImplementationSummary,
  type ReviewSummary,
  type ImplementationDiffResult,
} from '../api'
import { usePageBreadcrumbs } from '../navigation'
import Modal from '../components/Modal.vue'
import ReviewCards from '../components/ReviewCards.vue'
import ImplementationDiff from '../components/ImplementationDiff.vue'
import { implementationTitle, workflowStatusClass } from '../workflow'
interface Implementation extends ImplementationSummary {
  project_id: string
  project_name: string
  specs: { id: string; title: string; body: string; updated: number; provisional?: boolean }[]
  assets: { id: string; name: string }[]
  reviews: ReviewSummary[]
}
const route = useRoute(),
  item = ref<Implementation>(),
  confirming = ref(false),
  busy = ref(false)
const diff = ref<ImplementationDiffResult>(),
  diffLoading = ref(false),
  diffError = ref('')
const completionDiff = ref<ImplementationDiffResult>(),
  completionError = ref('')
async function loadCompletionDiff() {
  completionError.value = ''
  try {
    completionDiff.value = await api(`/implementations/${route.params.id}/completion-diff`)
  } catch (error) {
    completionError.value = error instanceof Error ? error.message : '完了時の差分を読み込めません'
  }
}
async function loadDiff() {
  if (diffLoading.value) return
  diffLoading.value = true
  diffError.value = ''
  try {
    diff.value = await api(`/implementations/${route.params.id}/diff`)
  } catch (error) {
    diffError.value = error instanceof Error ? error.message : 'diffを取得できません'
  } finally {
    diffLoading.value = false
  }
}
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
  if (item.value?.status === 'completed' && !completionDiff.value && !completionError.value) {
    await loadCompletionDiff()
  }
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
  await Promise.all([run(load), loadDiff()])
  timer = setInterval(() => run(load), PRESENCE_POLL_MS)
})
onUnmounted(() => clearInterval(timer))
</script>
<template>
  <main class="workflow-page">
    <p v-if="!item" class="empty">読み込み中…</p>
    <template v-else>
      <div class="page-heading">
        <h1>{{ implementationTitle(item.development_name, item.started) }}</h1>
        <span class="workflow-status" :class="workflowStatusClass(item.status)">{{
          item.status === 'in_progress' ? '進行中' : '完了'
        }}</span>
      </div>
      <p v-if="item.completed">完了 {{ date(item.completed) }} · {{ item.completed_by }}</p>
      <button v-if="item.status === 'in_progress'" :disabled="busy" @click="confirming = true">
        実装を完了する
      </button>
      <section class="workflow-section">
        <h2>前回の反映開始時点からの仕様書diff</h2>
        <p v-if="diffLoading" role="status">diffを読み込み中…</p>
        <div v-else-if="diffError" role="alert">
          <p>{{ diffError }}</p>
          <button class="secondary" @click="loadDiff">再取得</button>
        </div>
        <ImplementationDiff v-else-if="diff" :diff="diff" />
      </section>
      <section class="workflow-section">
        <h2>待機中のレビュー</h2>
        <ReviewCards :reviews="waiting" />
        <p v-if="!waiting.length" class="muted">待機中のレビューはありません。</p>
      </section>
      <RouterLink
        v-if="item.status === 'in_progress'"
        class="button workflow-primary review-request-link"
        :to="`/implementations/${item.id}/reviews/new`"
        >レビューを要求</RouterLink
      >
      <section
        v-if="item.reviews.some((review) => review.status === 'closed')"
        class="workflow-section"
      >
        <h2>終了したレビュー</h2>
        <ReviewCards :reviews="item.reviews.filter((review) => review.status === 'closed')" />
      </section>
      <section v-if="item.status === 'completed'" class="workflow-section">
        <h2>暫定仕様書の開始時→完了時diff</h2>
        <ImplementationDiff v-if="completionDiff" :diff="completionDiff" completion />
        <div v-else-if="completionError">
          <p class="muted">{{ completionError }}</p>
          <button class="secondary" @click="loadCompletionDiff">再取得</button>
        </div>
        <p v-else class="muted">差分を読み込み中…</p>
      </section>
      <section class="workflow-section">
        <h2>開始時点の仕様書</h2>
        <details v-for="spec in item.specs" :key="spec.id" class="snapshot-spec">
          <summary>
            <span v-if="spec.provisional" class="badge">暫定仕様書</span>{{ spec.title }} · 更新
            {{ date(spec.updated) }}
          </summary>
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
