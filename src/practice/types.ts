/** 单题复习计划（与 Rust practice.rs 的 PracticeCardState 字段一一对应） */
export interface PracticeCardState {
  question_id: number
  due_at: string
  interval_days: number
  ease: number
  repetitions: number
  lapses: number
  last_result: string
  last_reviewed_at: string
}

export interface PracticeSummary {
  total_questions: number
  due_count: number
  new_count: number
  today_count: number
  today_again: number
  today_hard: number
  today_good: number
  mastered_count: number
  wrong_count: number
}

export interface PracticeLogItem {
  id: number
  question_id: number
  result: string
  mode: string
  user_answer: string
  reviewed_at: string
}

/** 主动回忆的三种练习方式：挖空填空 / 遮罩回忆 / 选择题核对 */
export type PracticeMode = 'cloze' | 'recall' | 'choice'

/** SM-2 三档评分：忘记 / 模糊 / 记住 */
export type ReviewResult = 'again' | 'hard' | 'good'

/** 刷题队列筛选 */
export type PracticeQueue = 'due' | 'new' | 'wrong' | 'all'

export const RESULT_LABELS: Record<ReviewResult, string> = {
  again: '忘了',
  hard: '模糊',
  good: '记住'
}

export const QUEUE_LABELS: Record<PracticeQueue, string> = {
  due: '待复习',
  new: '新题',
  wrong: '错题重练',
  all: '全部题目'
}

export const MODE_LABELS: Record<PracticeMode, string> = {
  cloze: '挖空填空',
  recall: '遮罩回忆',
  choice: '选择题'
}
