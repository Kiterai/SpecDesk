import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { describe, expect, it } from 'vitest'
import App from './App.vue'
import Auth from './views/Auth.vue'

const screens = import.meta.glob<string>('./**/*.vue', {
  eager: true,
  query: '?raw',
  import: 'default',
})

describe('画面文言', () => {
  it.each(Object.entries(screens))('%s に装飾コピーや活用を促す文言を含めない', (_, source) => {
    expect(source).not.toMatch(
      /auth-story|brand-note|sidebar-tip|class="eyebrow"|しましょう|ようこそ/,
    )
  })
})

describe('認証画面の表示', () => {
  it.each([
    ['/login', 'ログイン'],
    ['/register', 'ユーザ登録'],
    ['/reset', '新しいパスワード'],
    ['/verify', 'メールアドレスを確認'],
  ])('%s は紹介欄のない単一フォームを表示する', async (path, heading) => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:pathMatch(.*)*', component: Auth }],
    })
    await router.push(path)
    await router.isReady()
    const html = await renderToString(createSSRApp(App).use(router))

    expect(html).toContain(`<h1>${heading}</h1>`)
    expect(html.match(/<section\b/g)).toHaveLength(1)
    expect(html).toContain('class="auth-form"')
    expect(html).not.toMatch(/auth-story|brand-note|eyebrow|<footer/)
    // Public registration is fail-closed until the deployment configuration loads.
    expect(html).not.toContain('アカウントを登録')
  })
})
