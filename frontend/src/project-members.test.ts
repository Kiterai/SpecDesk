import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { describe, expect, it } from 'vitest'
import ProjectMembers from './components/ProjectMembers.vue'
import dashboard from './views/Dashboard.vue?raw'
import management from './views/ProjectMembers.vue?raw'
import auth from './views/Auth.vue?raw'

async function render(canManage: boolean) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
  })
  await router.push('/')
  return renderToString(
    createSSRApp(ProjectMembers, {
      project: {
        id: 'p',
        can_manage_members: canManage,
        members: [
          { id: 'a', name: '管理者の長い表示名', account_id: 'Manager_ID', manager: true },
          { id: 'b', name: '一般メンバー', account_id: 'Regular_ID', manager: false },
        ],
      },
    }).use(router),
  )
}

describe('プロジェクトのメンバー管理', () => {
  it('サイドバーに名前・ID・管理アイコンを表示し、管理メンバーだけに管理画面の導線を出す', async () => {
    const manager = await render(true),
      regular = await render(false)
    expect(manager).toContain('Manager_ID')
    expect(manager).toContain('Regular_ID')
    expect(manager.match(/aria-label="管理メンバー"/g)).toHaveLength(1)
    expect(manager).toContain('href="/projects/p/members"')
    expect(regular).not.toContain('メンバー管理画面')
    expect(manager).not.toContain('メンバーを追加')
    expect(dashboard).not.toContain('openMembers')
  })
  it('名前・IDは別々の要素に分け、全文をtitleから確認できる', async () => {
    expect(await render(true)).toContain('title="管理者の長い表示名"')
    expect(await render(true)).toContain('<small title="Manager_ID">Manager_ID</small>')
  })
  it('管理画面の権限取得と本人以外への操作を専用APIに接続する', () => {
    expect(management).toContain('`/projects/${pid}/members`')
    expect(management).toContain('member.id === user?.id')
    expect(management).toContain('管理権限を付与')
    expect(management).toContain('管理権限を剥奪')
    expect(management).toContain('脱退させる')
  })
  it('公開登録は設定がオンの場合だけログイン画面から案内する', () => {
    expect(auth).toContain("api('/auth/config')")
    expect(auth).toContain("mode === 'login' && allowSignup")
    expect(auth).toContain("api('/signup', 'POST'")
    expect(auth).toContain('15分間有効')
    expect(auth).toContain("['invite', 'signup'].includes(data.kind)")
  })
})
