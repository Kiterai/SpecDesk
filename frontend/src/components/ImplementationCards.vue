<script setup lang="ts">
import { date, type ImplementationSummary } from '../api'
import { workflowDate } from '../workflow'
defineProps<{ implementations: ImplementationSummary[]; showDevelopment?: boolean }>()
</script>
<template>
  <div class="card-grid compact-grid implementation-cards">
    <RouterLink
      v-for="item in implementations"
      :key="item.id"
      :to="`/implementations/${item.id}`"
      class="spec-card implementation-card"
      :class="{ 'completed-card': item.status === 'completed' }"
    >
      <h3 v-if="showDevelopment">{{ item.development_name }}</h3>
      <h3 v-else class="implementation-card-date">{{ workflowDate(item.started) }}</h3>
      <small v-if="showDevelopment">開始 {{ date(item.started) }}</small>
      <small>{{ item.started_by }}</small>
      <small v-if="item.status === 'completed'">完了 {{ date(item.completed) }}</small>
    </RouterLink>
  </div>
</template>
