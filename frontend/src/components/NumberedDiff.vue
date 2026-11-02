<script setup lang="ts">
import type { NumberedDiffLine } from '../history-diff'
defineProps<{ lines: NumberedDiffLine[] }>()
</script>
<template>
  <pre
    class="numbered-diff"
  ><span v-for="(line,index) in lines" :key="index" :class="`patch-line patch-${line.kind}`"><span class="patch-number" aria-label="変更前の行番号">{{ line.oldLine ?? '' }}</span><span class="patch-number" aria-label="変更後の行番号">{{ line.newLine ?? '' }}</span><span class="patch-text">{{ line.text || ' ' }}</span></span></pre>
</template>
