import { createSSRApp, type Component } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { describe, expect, it } from 'vitest'
import Auth from './views/Auth.vue'
import Account from './views/Account.vue'
import NumberedDiff from './components/NumberedDiff.vue'
import { user } from './api'
import accountSource from './views/Account.vue?raw'
import dashboardSource from './views/Dashboard.vue?raw'
import editorSource from './views/Editor.vue?raw'
import memberSource from './views/ProjectMembers.vue?raw'

async function render(component: Component, path: string, props = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
  })
  await router.push(path)
  return renderToString(createSSRApp(component, props).use(router))
}

describe('公開IDと履歴・カードのUI', () => {
  it('招待登録で表示名・メールとは別にIDを必須入力させる', async () => {
    const html = await render(Auth, '/register')
    expect(html).toMatch(/autocomplete="username"[^>]*required/)
    expect(html).toContain('pattern="[A-Za-z0-9_]+"')
    expect(html).toContain('maxlength="64"')
    expect(html).toContain('大文字・小文字を区別せず')
    expect(await render(Auth, '/login')).not.toContain('autocomplete="username"')
  })
  it('設定に現在のIDを表示し、変更だけは確認モーダルを通す', async () => {
    const previous = user.value
    try {
      user.value = {
        id: 'internal',
        name: '表示名',
        account_id: 'Public_ID',
        email: 'private@example.test',
        admin: false,
      }
      const html = await render(Account, '/account')
      expect(html).toContain('value="Public_ID"')
      expect(accountSource).toContain('accountId.value !== user.value?.account_id && !confirmed')
      expect(accountSource).toContain('IDを変更して保存')
      expect(accountSource).toContain('confirm_account_id_change: confirmed')
    } finally {
      user.value = previous
    }
  })
  it('メンバー選択ではメールではなくIDを表示し、プロジェクトアイコンを削除する', () => {
    expect(memberSource).toContain('{{ candidate.account_id }}')
    expect(memberSource).not.toContain('{{ candidate.email }}')
    expect(dashboardSource).not.toContain('folder-icon')
    expect(dashboardSource).toContain('card-grid compact-grid project-grid')
  })
  it('履歴でも共通の2列の行番号と安全なテキスト描画を使う', async () => {
    expect(editorSource).toContain('<NumberedDiff :lines="changes" />')
    const html = await render(NumberedDiff, '/', {
      lines: [{ text: '<script>危険</script>', kind: 'removed', oldLine: 12, newLine: null }],
    })
    expect(html).toContain('aria-label="変更前の行番号">12</span>')
    expect(html).toContain('aria-label="変更後の行番号"></span>')
    expect(html).toContain('&lt;script&gt;')
    expect(html).not.toContain('<script>')
  })
})
