<script setup lang="ts">
import { ref } from 'vue'
import { api, run, MAX_NAME_LENGTH } from '../api'
import { encodeAttachments } from '../workflow'
import MarkdownInput from './MarkdownInput.vue'
const props = defineProps<{ implementation?: string; request?: string }>()
const emit = defineEmits<{ saved: [id: string] }>()
const title = ref(''),
  body = ref(''),
  files = ref<File[]>([]),
  busy = ref(false)
function pick(event: Event) {
  files.value = Array.from((event.target as HTMLInputElement).files || [])
}
async function submit(decision?: 'approved' | 'changes_requested') {
  if (props.request && !decision) return
  if (busy.value) return
  busy.value = true
  await run(async () => {
    const attachments = await encodeAttachments(files.value)
    const path = props.request
      ? `/reviews/${props.request}/comments`
      : `/implementations/${props.implementation}/reviews`
    const result = await api(path, 'POST', {
      title: title.value,
      body: body.value,
      decision,
      attachments,
    })
    emit('saved', result.id)
  })
  busy.value = false
}
</script>
<template>
  <form class="review-form" @submit.prevent="submit()">
    <fieldset :disabled="busy">
      <label v-if="!request"
        >タイトル<input v-model="title" required :maxlength="MAX_NAME_LENGTH"
      /></label>
      <MarkdownInput
        v-model="body"
        :disabled="busy"
        :label="request ? 'レビューコメント（Markdown）' : 'レビューリクエスト内容（Markdown）'"
      />
      <label>添付ファイル（10件・合計5MiBまで）<input type="file" multiple @change="pick" /></label>
      <div v-if="request" class="review-decision-buttons">
        <button type="button" :disabled="busy" @click="submit('approved')">承認</button>
        <button
          type="button"
          class="changes-requested-button"
          :disabled="busy"
          @click="submit('changes_requested')"
        >
          差し戻し
        </button>
      </div>
      <button v-else class="workflow-primary" :disabled="busy">
        {{ busy ? '送信中…' : 'レビューを要求' }}
      </button>
      <p v-if="busy && request" role="status">送信中…</p>
    </fieldset>
  </form>
</template>
