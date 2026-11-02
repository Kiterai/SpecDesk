import { diffLines } from 'diff'
import type { HistoryPatch } from './collaboration-model'

export interface NumberedDiffLine {
  text: string
  kind: string
  oldLine: number | null
  newLine: number | null
}

export function numberedHistoryDiff(
  previous: string,
  current: string,
  startLine = 1,
): NumberedDiffLine[] {
  let oldLine = startLine,
    newLine = startLine
  return diffLines(previous, current).flatMap((change) => {
    const lines = change.value.split('\n')
    if (lines.at(-1) === '') lines.pop()
    return lines.map((text) => ({
      text: text.replace(/\r$/, ''),
      kind: change.added ? 'added' : change.removed ? 'removed' : 'context',
      oldLine: change.added ? null : oldLine++,
      newLine: change.removed ? null : newLine++,
    }))
  })
}

export function historyDiffLines(revision: {
  previous_body: string
  body: string
  patches?: HistoryPatch[]
}): NumberedDiffLine[] {
  // Fragment coordinates are local to each edit, not a whole-document diff
  // that could mistakenly attribute another collaborator's changes.
  return revision.patches
    ? revision.patches.flatMap((patch) =>
        numberedHistoryDiff(patch.removed, patch.inserted, patch.line),
      )
    : numberedHistoryDiff(revision.previous_body, revision.body)
}
