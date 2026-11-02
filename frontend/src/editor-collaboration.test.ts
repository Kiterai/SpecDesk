import { describe, expect, it } from 'vitest'
import { hoverCharacterPosition } from './collaboration-model'

describe('行間を含む作者ホバー位置', () => {
  it('改行・空行でも近くの文字に対応する', () => {
    expect(hoverCharacterPosition('A\n\nB', 1)).toBe(0)
    expect(hoverCharacterPosition('A\n\nB', 2)).toBe(3)
    expect(hoverCharacterPosition('\nB', 0)).toBe(1)
  })
  it('末尾と絵文字の後半を有効な文字位置に補正する', () => {
    expect(hoverCharacterPosition('A🙂', 3)).toBe(1)
    expect(hoverCharacterPosition('A', 1)).toBe(0)
  })
  it('文字のない本文には作者を割り当てない', () => {
    expect(hoverCharacterPosition('', 0)).toBeUndefined()
    expect(hoverCharacterPosition('\n\n', 1)).toBeUndefined()
  })
})
