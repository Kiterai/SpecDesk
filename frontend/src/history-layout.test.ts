import { describe, expect, it } from 'vitest'
import modal from './components/Modal.vue?raw'
import editor from './views/Editor.vue?raw'

describe('編集履歴の独立スクロール', () => {
  it('履歴専用のモーダルクラスを適用できる', () => {
    expect(editor).toContain('panel-class="history-modal"')
    expect(modal).toContain(':class="[{ wide }, panelClass]"')
  })
  it('両ペインにキーボードでフォーカスできる名前を付ける', () => {
    expect(editor).toContain('panel-class="history-modal"')
    expect(editor).toMatch(/class="history-list"[^>]*aria-label="変更履歴一覧"[^>]*tabindex="0"/)
    expect(editor).toMatch(/class="history-diff"[^>]*aria-label="変更diff"[^>]*tabindex="0"/)
  })
  it('一覧とdiffのスクロール領域を別々の要素にする', () => {
    expect(editor).toContain('class="history-layout"')
    expect(editor).toContain('<nav class="history-list"')
    expect(editor).toContain('<div class="history-diff"')
  })
})
