<script setup lang="ts">
import { computed } from 'vue'
import { date, type ImplementationSummary, type ReviewSummary } from '../api'
import { workflowDate } from '../workflow'
import ReviewCards from './ReviewCards.vue'
const props = defineProps<{
  implementations: ImplementationSummary[]
  reviews: ReviewSummary[]
  showDevelopment?: boolean
  showCompleted?: boolean
}>()
const active = computed(() => props.implementations.filter((item) => item.status === 'in_progress'))
const completed = computed(() =>
  props.implementations.filter((item) => item.status === 'completed'),
)
</script>
<template>
  <section class="workflow-section">
    <div class="section-heading">
      <h2>
        進行中の実装 <span class="count">{{ active.length }}</span>
      </h2>
    </div>
    <div class="card-grid compact-grid">
      <RouterLink
        v-for="item in active"
        :key="item.id"
        :to="`/implementations/${item.id}`"
        class="spec-card"
      >
        <h3 v-if="showDevelopment">{{ item.development_name }}</h3>
        <h3 v-else class="implementation-card-date">{{ workflowDate(item.started) }}</h3>
        <small v-if="showDevelopment">開始 {{ date(item.started) }}</small>
        <small>{{ item.started_by }}</small>
      </RouterLink>
    </div>
    <p v-if="!active.length" class="empty compact">進行中の実装はありません。</p>
  </section>
  <section class="workflow-section">
    <div class="section-heading">
      <h2>
        待機中のレビュー <span class="count">{{ reviews.length }}</span>
      </h2>
    </div>
    <ReviewCards :reviews="reviews" :show-development="showDevelopment" />
    <p v-if="!reviews.length" class="empty compact">待機中のレビューはありません。</p>
  </section>
  <section v-if="showCompleted && completed.length" class="workflow-section">
    <div class="section-heading"><h2>完了した実装</h2></div>
    <ul class="workflow-list">
      <li v-for="item in completed" :key="item.id">
        <RouterLink :to="`/implementations/${item.id}`"
          >{{ date(item.started) }} 開始の実装</RouterLink
        >
        · 完了 {{ date(item.completed) }}
      </li>
    </ul>
  </section>
</template>
