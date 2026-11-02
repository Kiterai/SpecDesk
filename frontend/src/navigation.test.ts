import { afterEach, describe, expect, it } from 'vitest'
import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import App from './App.vue'
import { pageBreadcrumbs, projectBreadcrumbs } from './navigation'

afterEach(() => {
  pageBreadcrumbs.value = undefined
})

describe('ヘッダのパンくず', () => {
  const project = { id: 'project-1', name: 'プロジェクト名' }
  it('仕様書の階層と一覧リンクを作る', () => {
    expect(projectBreadcrumbs(project, '仕様', '仕様書名')).toEqual([
      { label: 'プロジェクト名', to: '/projects/project-1' },
      { label: '仕様', to: '/projects/project-1#specifications' },
      { label: '仕様書名' },
    ])
  })
  it('開発の階層と一覧リンクを作る', () => {
    expect(projectBreadcrumbs(project, '開発', '開発名')).toEqual([
      { label: 'プロジェクト名', to: '/projects/project-1' },
      { label: '開発', to: '/projects/project-1#developments' },
      { label: '開発名' },
    ])
  })
  it('ヘッダ内に一つだけ表示し、現在の項目はリンクにしない', async () => {
    const path = '/developments/development-1'
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:pathMatch(.*)*', component: { template: '<main />' } }],
    })
    await router.push(path)
    pageBreadcrumbs.value = { path, items: projectBreadcrumbs(project, '開発', '開発名') }
    const html = await renderToString(createSSRApp(App).use(router))
    expect(html.match(/aria-label="パンくずリスト"/g)).toHaveLength(1)
    expect(html).toContain('aria-current="page">開発名</span>')
    expect(html).toContain('href="/projects/project-1#developments"')
    expect(html).not.toContain('戻る')
  })
})
