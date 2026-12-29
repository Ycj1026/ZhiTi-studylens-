import type { QuestionSummary } from '../types'

export function indexQuestions(questions: readonly QuestionSummary[]) {
  const index = new Map<number, QuestionSummary>()
  for (const q of questions) index.set(q.id, q)
  return index
}

export function orderedQuestions(ids: readonly number[], byId: ReadonlyMap<number, QuestionSummary>) {
  const rows: QuestionSummary[] = []
  for (const id of ids) {
    const q = byId.get(id)
    if (q) rows.push(q)
  }
  return rows
}

export function firstMatches<T>(rows: readonly T[], limit: number, matches: (row: T) => boolean) {
  const found: T[] = []
  for (const row of rows) {
    if (matches(row)) found.push(row)
    if (found.length >= limit) break
  }
  return found
}
