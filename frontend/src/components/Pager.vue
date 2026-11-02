<script setup lang="ts">
import { computed } from 'vue'
import { PAGE_SIZE } from '../api'
const props = defineProps<{ count: number; modelValue: number }>()
const emit = defineEmits<{ 'update:modelValue': [number] }>()
const total = computed(() => Math.max(1, Math.ceil(props.count / PAGE_SIZE)))
</script>
<template>
  <nav class="pager" v-if="total > 1" aria-label="ページ切り替え">
    <button
      class="secondary"
      :disabled="modelValue <= 1"
      @click="emit('update:modelValue', modelValue - 1)"
    >
      ← 前へ</button
    ><span>{{ modelValue }} / {{ total }}</span
    ><button
      class="secondary"
      :disabled="modelValue >= total"
      @click="emit('update:modelValue', modelValue + 1)"
    >
      次へ →
    </button>
  </nav>
</template>
