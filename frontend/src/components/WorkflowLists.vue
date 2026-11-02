<script setup lang="ts">
import { computed } from 'vue'
import { type ImplementationSummary, type ReviewSummary } from '../api'
import ReviewCards from './ReviewCards.vue'
import ImplementationCards from './ImplementationCards.vue'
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
    <ImplementationCards :implementations="active" :show-development="showDevelopment" />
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
    <div class="section-heading">
      <h2>
        完了した実装 <span class="count">{{ completed.length }}</span>
      </h2>
    </div>
    <ImplementationCards :implementations="completed" :show-development="showDevelopment" />
  </section>
</template>
