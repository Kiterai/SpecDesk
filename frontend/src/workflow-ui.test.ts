import { createSSRApp, type Component } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { describe, expect, it } from 'vitest'
import WorkflowLists from './components/WorkflowLists.vue'
import ImplementationCards from './components/ImplementationCards.vue'
import ReviewCards from './components/ReviewCards.vue'
import ReviewForm from './components/ReviewForm.vue'
import ImplementationDiff from './components/ImplementationDiff.vue'
import WorkerPermissions from './components/WorkerPermissions.vue'
import dashboardSource from './views/Dashboard.vue?raw'
import implementationSource from './views/Implementation.vue?raw'
import reviewSource from './views/Review.vue?raw'
import editorSource from './views/Editor.vue?raw'

async function render(component: Component, props: Record<string, unknown>) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
  })
  await router.push('/')
  return renderToString(createSSRApp(component, props).use(router))
}
const review = {
  id: 'review',
  implementation_id: 'implementation',
  title: '確認依頼',
  status: 'open',
  created: 1,
  created_by: '発行者',
  project_name: 'プロジェクトA',
  development_name: '開発A',
}

describe('実装とレビューのカード・入力UI', () => {
  it('ワーカー権限を個別に選択でき、暫定仕様書の基本編集権限も明示する', async () => {
    const html = await render(WorkerPermissions, { modelValue: [] })
    expect(html).toContain('value="review"')
    expect(html).toContain('value="complete"')
    expect(html).not.toContain('checked')
    expect(html).toContain('暫定仕様書の編集は常に可能')
    const selected = await render(WorkerPermissions, { modelValue: ['complete'], disabled: true })
    expect(selected).toMatch(/<input(?=[^>]*value="complete")(?=[^>]*\bchecked\b)[^>]*>/)
    expect(selected).toContain('disabled')
  })
  it('暫定仕様書の検索・ページング・実装中のグレー表示を独立して持つ', () => {
    expect(dashboardSource).toContain('id="provisional-specifications"')
    expect(dashboardSource).toContain('v-model="provisionalSearch"')
    expect(dashboardSource).toContain('v-model="provisionalPage"')
    expect(dashboardSource).toContain("'provisional-locked': !!activeImplementation")
    expect(dashboardSource).toContain('!activeImplementation &&')
  })
  it('実装中の暫定エディタはプレビューのみで自動送信も抑制する', () => {
    expect(editorSource).toContain('readOnly.value = !!s.read_only')
    expect(editorSource).toContain('if (readOnly.value) return')
    expect(editorSource).toContain('v-show="!readOnly" ref="editorHost"')
    expect(editorSource).toContain('v-if="preview || readOnly"')
    expect(editorSource).toContain('EditorState.readOnly.of(readOnly.value)')
    expect(editorSource).toContain("message.type === 'access'")
  })
  it('暫定仕様書をdiffで区別し、完了diffには開始から完了の日時を表示する', async () => {
    const html = await render(ImplementationDiff, {
      completion: true,
      diff: {
        initial: false,
        previous_started: 1,
        started: 2,
        specs: [
          {
            spec_id: 'draft',
            provisional: true,
            change: 'added',
            current: { title: 'draft title', body: '' },
            previous: null,
            unified_diff: '',
            diff_mode: 'line',
          },
        ],
        assets: [],
      },
    })
    expect(html).toContain('暫定仕様書')
    expect(html).toContain('draft title')
    expect(html).toContain('完了')
    expect(html).not.toContain('前回開始')
    expect(implementationSource).toContain('/completion-diff')
  })
  it('登録済みキーの権限を再発行なしで変更する導線を持つ', () => {
    expect(dashboardSource).toContain('権限を変更')
    expect(dashboardSource).toContain('saveWorkerPermissions')
    expect(dashboardSource).toContain('permissions: workerPermissions.value')
    expect(dashboardSource).toContain('worker.permissions.join')
  })
  it('実装画面とレビュー画面は同じ状態別の配色を使う', () => {
    expect(implementationSource).toContain(':class="workflowStatusClass(item.status)"')
    expect(reviewSource).toContain(':class="workflowStatusClass(item.status)"')
  })
  it('開発の実装カードは開始日時を見出しにし、固定の説明を表示しない', async () => {
    const html = await render(ImplementationCards, {
      implementations: [
        {
          id: 'implementation',
          status: 'in_progress',
          started: new Date(2026, 9, 24, 12, 34).getTime(),
          started_by: '担当者',
        },
      ],
      reviews: [],
    })
    expect(html).toContain('implementation-card-date')
    expect(html).toContain('2026/10/24 12:34')
    expect(html).not.toContain('仕様書の反映作業')
  })
  it('一覧には完了した実装だけをグレーのカードで表示し、完了日時も保持する', async () => {
    const started = new Date(2026, 9, 24, 12, 34).getTime()
    const html = await render(WorkflowLists, {
      implementations: [
        { id: 'active', status: 'in_progress', started, started_by: '開始者' },
        {
          id: 'completed',
          status: 'completed',
          started,
          started_by: '開始者',
          completed: started + 60_000,
        },
      ],
      reviews: [],
      showCompleted: true,
    })
    expect(html.match(/class="spec-card implementation-card completed-card"/g)).toHaveLength(1)
    expect(html.match(/class="implementation-card-date"/g)).toHaveLength(1)
    expect(html).not.toContain('href="/implementations/active"')
    expect(html).toContain('href="/implementations/completed"')
    expect(html).toContain('完了した実装')
    expect(html).toContain('完了 ')
    expect(html).not.toContain('workflow-list')
    expect(html).not.toContain('進行中の実装')
  })
  it('レビューはリンク付きカードにし、ホームではプロジェクトと開発を表示できる', async () => {
    const html = await render(ReviewCards, {
      reviews: [review],
      showProject: true,
      showDevelopment: true,
    })
    expect(html).toContain('class="spec-card pending-review-card"')
    expect(html).toContain('href="/reviews/review"')
    for (const value of ['確認依頼', '発行者', 'プロジェクトA', '開発A'])
      expect(html).toContain(value)
  })
  it('コメントの回答は承認・差し戻しの2ボタンにし、Markdown入力を使う', async () => {
    const html = await render(ReviewForm, { request: 'review' })
    expect(html).toContain('review-decision-buttons')
    expect(html).toContain('承認</button>')
    expect(html).toMatch(/差し戻し\s*<\/button>/)
    expect(html).toContain('markdown-input')
    expect(html).not.toMatch(/<textarea|<select|レビューを送信/)
  })
  it('クローズしたレビューだけをグレーのカードにする', async () => {
    const html = await render(ReviewCards, {
      reviews: [review, { ...review, id: 'closed', status: 'closed' }],
    })
    expect(html.match(/class="spec-card completed-card"/g)).toHaveLength(1)
    expect(html.match(/class="spec-card pending-review-card"/g)).toHaveLength(1)
  })
  it('新規リクエストはタイトルとMarkdown入力を持つ', async () => {
    const html = await render(ReviewForm, { implementation: 'implementation' })
    expect(html).toContain('タイトル')
    expect(html).toContain('markdown-input')
    expect(html).toContain('レビューを要求</button>')
    expect(html).not.toContain('review-decision-buttons')
  })
  it('終了したレビューに承認・差し戻し・実装完了クローズの結果を表示する', async () => {
    const html = await render(ReviewCards, {
      reviews: [
        { ...review, id: 'approved', status: 'closed', decision: 'approved' },
        { ...review, id: 'returned', status: 'closed', decision: 'changes_requested' },
        {
          ...review,
          id: 'completed',
          status: 'closed',
          decision: null,
          close_reason: 'implementation_completed',
        },
      ],
    })
    for (const result of ['承認', '差し戻し', '実装完了によりクローズ'])
      expect(html).toContain(result)
    expect(html.match(/class="review-outcome"/g)).toHaveLength(3)
  })
  it('仕様書diffは追加・削除を塗り分け、改名も表示し、HTMLを実行しない', async () => {
    const html = await render(ImplementationDiff, {
      diff: {
        initial: false,
        started: 2,
        previous_started: 1,
        assets: [],
        specs: [
          {
            spec_id: 's',
            change: 'modified',
            previous: { title: '旧タイトル' },
            current: { title: '新タイトル' },
            unified_diff:
              '--- a/specs/s.md\n+++ b/specs/s.md\n@@ -1,1 +1,1 @@\n-old\n+<script>test</script>\n',
            diff_mode: 'line',
          },
        ],
      },
    })
    expect(html).toContain('旧タイトル → 新タイトル')
    expect(html).toContain('patch-added')
    expect(html).toContain('patch-removed')
    expect(html).toContain('&lt;script&gt;')
    expect(html).not.toContain('<script>')
    expect(html).not.toContain('a/specs/s.md')
    expect(html).not.toContain('b/specs/s.md')
    expect(html).toContain('aria-label="変更前の行番号">1</span>')
    expect(html).toContain('aria-label="変更後の行番号">1</span>')
  })
  it('初回・変更なしのdiffの説明を表示する', async () => {
    expect(
      await render(ImplementationDiff, { diff: { initial: true, specs: [], assets: [] } }),
    ).toContain('初回の反映')
    expect(
      await render(ImplementationDiff, {
        diff: { initial: false, started: 2, previous_started: 1, specs: [], assets: [] },
      }),
    ).toContain('変更はありません')
  })
})
