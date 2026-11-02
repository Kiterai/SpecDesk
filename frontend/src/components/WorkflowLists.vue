<script setup lang="ts">
import { computed } from 'vue'
import { date, type ImplementationSummary, type ReviewSummary } from '../api'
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
        <h3>{{ showDevelopment ? item.development_name : '仕様書の反映作業' }}</h3>
        <small>開始 {{ date(item.started) }}</small
        ><small>{{ item.started_by }}</small>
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
    <div class="card-grid compact-grid">
      <RouterLink
        v-for="item in reviews"
        :key="item.id"
        :to="`/reviews/${item.id}`"
        class="spec-card"
      >
        <h3>{{ item.title }}</h3>
        <small v-if="showDevelopment">{{ item.development_name }}</small>
        <small>要求 {{ date(item.created) }}</small
        ><small>{{ item.created_by }}</small>
      </RouterLink>
    </div>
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
