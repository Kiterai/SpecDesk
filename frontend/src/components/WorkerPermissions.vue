<script setup lang="ts">
import type { WorkerPermission } from '../api'
defineProps<{ disabled?: boolean }>()
const permissions = defineModel<WorkerPermission[]>({ required: true })
</script>
<template>
  <fieldset class="worker-permissions" :disabled="disabled">
    <legend>APIキーの権限</legend>
    <label
      ><input v-model="permissions" type="checkbox" value="review" />review：レビューを要求</label
    ><label
      ><input v-model="permissions" type="checkbox" value="complete" />complete：実装を完了</label
    ><small class="muted">未選択の場合は読み取り専用です。</small>
  </fieldset>
</template>
