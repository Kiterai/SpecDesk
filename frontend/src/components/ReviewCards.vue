<script setup lang="ts">
import { date, type ReviewSummary } from '../api'
defineProps<{ reviews: ReviewSummary[]; showDevelopment?: boolean; showProject?: boolean }>()
</script>
<template>
  <div class="card-grid compact-grid review-cards">
    <RouterLink
      v-for="item in reviews"
      :key="item.id"
      :to="`/reviews/${item.id}`"
      class="spec-card"
      :class="{ 'completed-card': item.status === 'closed' }"
    >
      <h3>{{ item.title }}</h3>
      <small v-if="showProject">{{ item.project_name }}</small>
      <small v-if="showDevelopment">{{ item.development_name }}</small>
      <small>要求 {{ date(item.created) }}</small
      ><small>{{ item.created_by }}</small>
    </RouterLink>
  </div>
</template>
