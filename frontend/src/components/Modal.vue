<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from 'vue'
defineProps<{ title: string; wide?: boolean; panelClass?: string }>()
const emit = defineEmits<{ close: [] }>()
const panel = ref<HTMLElement>()
const previous = document.activeElement as HTMLElement | null
function key(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
  if (e.key === 'Tab') {
    const nodes = panel.value?.querySelectorAll<HTMLElement>(
      'button:not(:disabled),input,select,textarea,a[href],[tabindex="0"]',
    )
    if (!nodes?.length) return
    const first = nodes[0]!,
      last = nodes[nodes.length - 1]!
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault()
      last.focus()
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault()
      first.focus()
    }
  }
}
onMounted(() => {
  document.addEventListener('keydown', key)
  const firstInput = panel.value?.querySelector<HTMLElement>('input:not([disabled])')
  const firstControl = firstInput || panel.value?.querySelector<HTMLElement>('button')
  firstControl?.focus()
})
onBeforeUnmount(() => {
  document.removeEventListener('keydown', key)
  previous?.focus()
})
</script>
<template>
  <Teleport to="body"
    ><div class="modal-backdrop" @click.self="emit('close')">
      <section
        ref="panel"
        class="modal"
        :class="[{ wide }, panelClass]"
        role="dialog"
        aria-modal="true"
        aria-labelledby="modal-title"
      >
        <header class="section-heading">
          <h2 id="modal-title">{{ title }}</h2>
          <button class="ghost" @click="emit('close')" aria-label="閉じる">×</button>
        </header>
        <slot />
      </section></div
  ></Teleport>
</template>
