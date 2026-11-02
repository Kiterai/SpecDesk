<script setup lang="ts">
import { ref } from 'vue'
import { api, run, MAX_NAME_LENGTH } from '../api'
import { encodeAttachments } from '../workflow'
const props = defineProps<{ implementation?: string; request?: string }>()
const emit = defineEmits<{ saved: [id: string] }>()
const title = ref(''),
  body = ref(''),
  decision = ref('approved'),
  files = ref<File[]>([]),
  busy = ref(false)
function pick(event: Event) {
  files.value = Array.from((event.target as HTMLInputElement).files || [])
}
async function submit() {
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
      decision: decision.value,
      attachments,
    })
    emit('saved', result.id)
  })
  busy.value = false
}
</script>
<template>
  <form class="review-form" @submit.prevent="submit">
    <fieldset :disabled="busy">
      <label v-if="!request"
        >タイトル<input v-model="title" required :maxlength="MAX_NAME_LENGTH"
      /></label>
      <label
        >{{ request ? 'レビューコメント（Markdown）' : 'レビューリクエスト内容（Markdown）'
        }}<textarea v-model="body" rows="10"></textarea>
      </label>
      <label>添付ファイル（10件・合計5MiBまで）<input type="file" multiple @change="pick" /></label>
      <label v-if="request"
        >判定<select v-model="decision">
          <option value="approved">承認</option>
          <option value="changes_requested">差し戻し</option>
        </select></label
      >
      <button :disabled="busy">
        {{ busy ? '送信中…' : request ? 'レビューを送信' : 'レビューを要求' }}
      </button>
    </fieldset>
  </form>
</template>
