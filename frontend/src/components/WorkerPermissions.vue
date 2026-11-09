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
    ><small class="muted">参照と暫定仕様書の編集は常に可能です。</small>
  </fieldset>
</template>
