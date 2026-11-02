<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
const props = defineProps<{
  x: number
  y: number
  items: { label: string; run: () => void; danger?: boolean }[]
}>()
const emit = defineEmits<{ close: [] }>()
const panel = ref<HTMLElement>()
let previous: HTMLElement | null = null
let disposed = false
const position = ref({ left: props.x, top: props.y })
const VIEWPORT_MARGIN = 8
function closeOutside(event: PointerEvent) {
  if (!panel.value?.contains(event.target as Node)) emit('close')
}
function close() {
  emit('close')
}
function select(item: (typeof props.items)[number]) {
  emit('close')
  item.run()
}
function key(event: KeyboardEvent) {
  if (event.key === 'Escape' || event.key === 'Tab') emit('close')
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
  event.preventDefault()
  const buttons = [...(panel.value?.querySelectorAll<HTMLButtonElement>('button') || [])]
  const index = buttons.indexOf(document.activeElement as HTMLButtonElement)
  const next =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? buttons.length - 1
        : (index + (event.key === 'ArrowUp' ? -1 : 1) + buttons.length) % buttons.length
  buttons[next]?.focus()
}
onMounted(async () => {
  previous = document.activeElement as HTMLElement | null
  await nextTick()
  if (disposed || !panel.value) return
  const bounds = panel.value.getBoundingClientRect()
  position.value = {
    left: Math.max(VIEWPORT_MARGIN, Math.min(props.x, innerWidth - bounds.width - VIEWPORT_MARGIN)),
    top: Math.max(
      VIEWPORT_MARGIN,
      Math.min(props.y, innerHeight - bounds.height - VIEWPORT_MARGIN),
    ),
  }
  panel.value?.querySelector('button')?.focus()
  document.addEventListener('pointerdown', closeOutside)
  document.addEventListener('keydown', key)
  window.addEventListener('resize', close)
  window.addEventListener('scroll', close, true)
})
onBeforeUnmount(() => {
  disposed = true
  if (panel.value?.contains(document.activeElement)) previous?.focus()
  document.removeEventListener('pointerdown', closeOutside)
  document.removeEventListener('keydown', key)
  window.removeEventListener('resize', close)
  window.removeEventListener('scroll', close, true)
})
</script>
<template>
  <Teleport to="body"
    ><div
      ref="panel"
      class="context-menu card-context-menu"
      role="menu"
      aria-label="操作メニュー"
      :style="{ left: `${position.left}px`, top: `${position.top}px` }"
      @contextmenu.prevent.stop
    >
      <button
        v-for="item in items"
        :key="item.label"
        type="button"
        role="menuitem"
        class="ghost"
        :class="{ removed: item.danger }"
        @click="select(item)"
      >
        {{ item.label }}
      </button>
    </div></Teleport
  >
</template>
