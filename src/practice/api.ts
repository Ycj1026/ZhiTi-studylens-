import { invoke, isTauri } from '@tauri-apps/api/core'
import type { PracticeLogItem, PracticeSummary } from './types'

export interface PracticeApi {
  all(): Promise<import('./types').PracticeCardState[]>
  summary(): Promise<PracticeSummary>
  review(
    questionId: number,
    result: import('./types').ReviewResult,
    mode: import('./types').PracticeMode,
    userAnswer: string
  ): Promise<import('./types').PracticeCardState>
  reset(questionId?: number): Promise<void>
  logs(limit?: number): Promise<PracticeLogItem[]>
}

function assertDesktop(): void {
  if (!isTauri()) throw new Error('请从电脑上的 StudyLens-desktop 启动')
}

export const practiceApi: PracticeApi = {
  async all() {
    assertDesktop()
    return await invoke('practice_all')
  },
  async summary() {
    assertDesktop()
    return await invoke('practice_summary')
  },
  async review(questionId, result, mode, userAnswer) {
    assertDesktop()
    return await invoke('practice_review', {
      questionId,
      result,
      mode,
      userAnswer
    })
  },
  async reset(questionId) {
    assertDesktop()
    await invoke('practice_reset', { questionId: questionId ?? null })
  },
  async logs(limit = 50) {
    assertDesktop()
    return await invoke('practice_logs', { limit })
  }
}
