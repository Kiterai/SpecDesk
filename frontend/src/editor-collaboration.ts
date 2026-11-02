import { StateEffect, StateField, type Extension } from '@codemirror/state'
import {
  Decoration,
  EditorView,
  ViewPlugin,
  WidgetType,
  showTooltip,
  type Tooltip,
  type DecorationSet,
  type ViewUpdate,
} from '@codemirror/view'
import { Cursor, type LoroDoc } from 'loro-crdt/browser'
import { date } from './api'
import {
  AUTHORSHIP_HOVER_MS,
  AuthorshipIndex,
  authorshipAt,
  authorshipSignature,
  collaborationColor,
  decodeBytes,
  mixedAuthorshipRuns,
  hoverCharacterPosition,
  type AuthorshipRun,
  type RemoteCursor,
} from './collaboration-model'

export const refreshCollaboration = StateEffect.define<null>()
const setAuthorshipTooltip = StateEffect.define<Tooltip | null>()
const authorshipTooltip = StateField.define<Tooltip | null>({
  create: () => null,
  update(value, transaction) {
    if (
      transaction.docChanged ||
      transaction.effects.some((effect) => effect.is(refreshCollaboration))
    )
      value = null
    for (const effect of transaction.effects)
      if (effect.is(setAuthorshipTooltip)) value = effect.value
    return value
  },
  provide: (field) => showTooltip.from(field),
})

class RemoteCaret extends WidgetType {
  constructor(
    readonly name: string,
    readonly color: string,
    readonly client: string,
  ) {
    super()
  }
  eq(other: RemoteCaret) {
    return other.name === this.name && other.color === this.color && other.client === this.client
  }
  toDOM() {
    const caret = document.createElement('span')
    caret.className = 'remote-caret'
    caret.style.setProperty('--cursor-color', this.color)
    caret.setAttribute('aria-label', `${this.name}のカーソル`)
    const label = document.createElement('span')
    label.className = 'remote-caret-label'
    label.textContent = this.name
    caret.append(label)
    return caret
  }
  ignoreEvent() {
    return true
  }
}

function cursorOffset(doc: LoroDoc, encoded: string): number | undefined {
  let cursor: Cursor | undefined
  try {
    cursor = Cursor.decode(decodeBytes(encoded))
    const result = doc.getCursorPos(cursor)
    result?.update?.free()
    return result?.offset
  } catch {
    return undefined
  } finally {
    cursor?.free()
  }
}

export function editorCollaboration(
  doc: LoroDoc,
  authors: AuthorshipIndex,
  getCursors: () => RemoteCursor[],
  getClient: () => string,
): Extension {
  const text = doc.getText('content')
  let summaryVersion = ''
  const summaries = new Map<number, boolean>()
  function build(view: EditorView): DecorationSet {
    if (text.length !== view.state.doc.length) return Decoration.none
    const version = `${JSON.stringify(doc.frontiers())}:${authors.version}`
    if (version !== summaryVersion) {
      summaries.clear()
      summaryVersion = version
    }
    const decorations = []
    const runs: AuthorshipRun[] = []
    for (const range of view.visibleRanges) {
      let position = range.from
      let last: AuthorshipRun | undefined
      for (const char of view.state.doc.sliceString(range.from, range.to)) {
        const end = position + char.length
        if (char !== '\n') {
          const signature = authorshipSignature(authorshipAt(text, authors, position))
          const line = view.state.doc.lineAt(position).number
          if (last && last.to === position && last.line === line && last.signature === signature)
            last.to = end
          else {
            last = { from: position, to: end, line, signature }
            runs.push(last)
          }
        } else last = undefined
        position = end
      }
    }
    const visibleMixed = new Set(mixedAuthorshipRuns(runs).map((run) => run.line))
    const byLine = new Map<number, AuthorshipRun[]>()
    for (const run of runs) {
      const row = byLine.get(run.line) || []
      row.push(run)
      byLine.set(run.line, row)
    }
    for (const [number, row] of byLine) {
      if (summaries.has(number)) continue
      if (visibleMixed.has(number)) {
        summaries.set(number, true)
        continue
      }
      // Wrapped/folded long lines may have other authors outside the viewport.
      // Inspect uncovered ranges once per CRDT/metadata version, without decorating hidden text.
      const line = view.state.doc.line(number)
      const expected = row[0]!.signature
      let position = line.from,
        mixed = false
      const scan = (from: number, to: number) => {
        let pos = from
        for (const char of view.state.doc.sliceString(from, to)) {
          if (authorshipSignature(authorshipAt(text, authors, pos)) !== expected) return true
          pos += char.length
        }
        return false
      }
      for (const run of row) {
        if (scan(position, run.from)) {
          mixed = true
          break
        }
        position = run.to
      }
      if (!mixed) mixed = scan(position, line.to)
      summaries.set(number, mixed)
    }
    for (const run of runs.filter((run) => summaries.get(run.line)))
      decorations.push(
        Decoration.mark({
          class: 'authorship-region',
          attributes: { style: `--authorship-color:${collaborationColor(run.signature, true)}` },
        }).range(run.from, run.to),
      )
    for (const cursor of getCursors()) {
      if (cursor.client_id === getClient()) continue
      const head = cursorOffset(doc, cursor.head),
        anchor = cursorOffset(doc, cursor.anchor)
      if (
        head === undefined ||
        anchor === undefined ||
        head > view.state.doc.length ||
        anchor > view.state.doc.length
      )
        continue
      const color = collaborationColor(cursor.user_id)
      if (head !== anchor)
        decorations.push(
          Decoration.mark({
            class: 'remote-selection',
            attributes: { style: `--selection-color:${collaborationColor(cursor.user_id, true)}` },
          }).range(Math.min(head, anchor), Math.max(head, anchor)),
        )
      decorations.push(
        Decoration.widget({
          widget: new RemoteCaret(cursor.user_name, color, cursor.client_id),
          side: 1,
        }).range(head),
      )
    }
    return Decoration.set(decorations, true)
  }
  const plugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet
      constructor(view: EditorView) {
        this.decorations = build(view)
      }
      update(update: ViewUpdate) {
        if (
          update.docChanged ||
          update.viewportChanged ||
          update.transactions.some((transaction) =>
            transaction.effects.some((effect) => effect.is(refreshCollaboration)),
          )
        )
          this.decorations = build(update.view)
      }
    },
    { decorations: (value) => value.decorations },
  )
  function tooltipAt(view: EditorView, x: number, y: number): Tooltip | null {
    const pos = view.posAtCoords({ x, y }, false)
    if (pos === null) return null
    const coords = view.coordsAtPos(pos)
    const position = hoverCharacterPosition(
      view.state.doc.toString(),
      coords && x < coords.left ? pos - 1 : pos,
    )
    if (position === undefined) return null
    const author = authorshipAt(text, authors, position)
    return {
      pos: position,
      above: true,
      create: () => {
        const dom = document.createElement('div')
        dom.className = 'authorship-tooltip'
        if (author) {
          const name = document.createElement('strong')
          name.textContent = author.user_name
          const time = document.createElement('span')
          time.textContent = `${date(author.written_at)}（サーバー記録時刻）`
          dom.append(name, time)
        } else dom.textContent = '作成者・日時の記録なし'
        return { dom }
      },
    }
  }
  // Use nearest text positions rather than glyph rectangles, which exclude line spacing.
  const hover = ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined
      constructor(readonly view: EditorView) {}
      clear() {
        clearTimeout(this.timer)
        this.timer = undefined
      }
      hide() {
        this.clear()
        if (this.view.state.field(authorshipTooltip))
          this.view.dispatch({ effects: setAuthorshipTooltip.of(null) })
      }
      move(event: MouseEvent) {
        this.hide()
        if (!(event.target instanceof Node) || !this.view.contentDOM.contains(event.target)) return
        const { clientX, clientY } = event
        this.timer = setTimeout(() => {
          this.timer = undefined
          this.view.dispatch({
            effects: setAuthorshipTooltip.of(tooltipAt(this.view, clientX, clientY)),
          })
        }, AUTHORSHIP_HOVER_MS)
      }
      update(update: ViewUpdate) {
        if (
          update.docChanged ||
          update.viewportChanged ||
          update.transactions.some((transaction) =>
            transaction.effects.some((effect) => effect.is(refreshCollaboration)),
          )
        )
          this.clear()
      }
      destroy() {
        this.clear()
      }
    },
    {
      eventHandlers: {
        mousemove(event) {
          this.move(event)
        },
        mouseleave() {
          this.hide()
        },
        mousedown() {
          this.hide()
        },
      },
    },
  )
  return [plugin, authorshipTooltip, hover]
}
