import { computed, onBeforeUnmount, shallowRef, watchEffect } from 'vue'
import { useRoute } from 'vue-router'

export interface Breadcrumb {
  label: string
  to?: string
}
export const pageBreadcrumbs = shallowRef<{ path: string; items: Breadcrumb[] }>()

export function projectBreadcrumbs(
  project: { id: string; name: string },
  section?: '仕様' | '開発',
  current?: string,
): Breadcrumb[] {
  const path = `/projects/${project.id}`
  const items: Breadcrumb[] = [{ label: project.name, to: section ? path : undefined }]
  if (section)
    items.push({
      label: section,
      to: `${path}#${section === '仕様' ? 'specifications' : 'developments'}`,
    })
  if (current) items.push({ label: current })
  return items
}

export function usePageBreadcrumbs(getItems: () => Breadcrumb[]) {
  const route = useRoute()
  const state = computed(() => ({ path: route.fullPath, items: getItems() }))
  watchEffect(() => {
    pageBreadcrumbs.value = state.value
  })
  onBeforeUnmount(() => {
    if (pageBreadcrumbs.value === state.value) pageBreadcrumbs.value = undefined
  })
}
