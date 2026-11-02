<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Compartment, EditorState } from '@codemirror/state'
import { EditorView } from '@codemirror/view'
import { markdown } from '@codemirror/lang-markdown'
import { basicSetup } from 'codemirror'

const props = defineProps<{ modelValue: string; label: string; disabled?: boolean }>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()
const host = ref<HTMLElement>()
const editable = new Compartment()
let view: EditorView | undefined
const editability = () => [
  EditorState.readOnly.of(!!props.disabled),
  EditorView.editable.of(!props.disabled),
]
onMounted(() => {
  view = new EditorView({
    parent: host.value,
    state: EditorState.create({
      doc: props.modelValue,
      extensions: [
        basicSetup,
        markdown(),
        EditorView.lineWrapping,
        EditorView.contentAttributes.of({ 'aria-label': props.label, 'aria-multiline': 'true' }),
        editable.of(editability()),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) emit('update:modelValue', update.state.doc.toString())
        }),
      ],
    }),
  })
})
watch(
  () => props.modelValue,
  (value) => {
    if (view && view.state.doc.toString() !== value)
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: value } })
  },
)
watch(
  () => props.disabled,
  () => view?.dispatch({ effects: editable.reconfigure(editability()) }),
)
onBeforeUnmount(() => view?.destroy())
</script>
<template>
  <div class="markdown-input-field">
    <span class="field-label">{{ label }}</span>
    <div ref="host" class="markdown-input" :class="{ disabled }"></div>
  </div>
</template>
