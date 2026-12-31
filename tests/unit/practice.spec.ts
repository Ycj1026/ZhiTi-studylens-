import { describe, expect, it } from 'vitest'
import {
  buildClozeSegments,
  checkAnswer,
  defaultMode,
  dueLabel,
  extractAnswerKey,
  parseOptions,
  selectQueue,
  splitSteps
} from '../../src/practice/scheduler'
import type { PracticeCardState } from '../../src/practice/types'

function card(question_id: number, due_at: string, last_result = 'good'): PracticeCardState {
  return {
    question_id,
    due_at,
    interval_days: 1,
    ease: 2.5,
    repetitions: 1,
    lapses: 0,
    last_result,
    last_reviewed_at: due_at
  }
}

describe('practice scheduler', () => {
  it('builds cloze blanks from ==marked== text and keeps formulas intact', () => {
    const segments = buildClozeSegments('已知 $x^2=4$，则 ==x 的值==为 ==2 或 -2==。', 4)
    expect(segments.filter((segment) => segment.blank).map((segment) => segment.text)).toEqual(['x 的值', '2 或 -2'])
    expect(segments.some((segment) => segment.text.includes('$x^2=4$'))).toBe(true)
    expect(segments.filter((segment) => segment.blank).length).toBeLessThanOrEqual(6)
  })

  it('caps auto-generated blanks between one and six', () => {
    const long =
      '牛顿第二定律表明，物体的加速度跟所受合外力成正比，跟物体的质量成反比，加速度的方向跟合外力的方向相同；在光滑水平面上，若合力恒定，则物体做匀加速直线运动。'
    const segments = buildClozeSegments(long, 5)
    const blanks = segments.filter((segment) => segment.blank)
    expect(blanks.length).toBeGreaterThanOrEqual(1)
    expect(blanks.length).toBeLessThanOrEqual(5)
    expect(segments.map((segment) => segment.text).join('')).toBe(long)
  })

  it('parses options in both multiline and inline layouts', () => {
    const multiline = parseOptions('下列说法正确的是？\nA. 甲\nB. 乙\nC. 丙\nD. 丁')
    expect(multiline.map((item) => item.letter)).toEqual(['A', 'B', 'C', 'D'])
    expect(multiline[1].text).toBe('乙')

    const inline = parseOptions('A. 甲  B. 乙  C. 丙  D. 丁')
    expect(inline.length).toBe(4)
    expect(inline[3].text).toBe('丁')
  })

  it('extracts answer key from choice and fill answers', () => {
    expect(extractAnswerKey('故选 B', '单选题')).toBe('B')
    expect(extractAnswerKey('答案：C', '多选题')).toBe('C')
    expect(extractAnswerKey('答案：正确', '判断题')).toBe('正确')
    expect(extractAnswerKey('参考答案：x=2', '填空题')).toBe('x=2')
  })

  it('checks normalized user answers', () => {
    expect(checkAnswer('B', '答案：B')).toBe(true)
    expect(checkAnswer('Ａ', '答案：A')).toBe(true)
    expect(checkAnswer('x = 2', '参考答案：x=2')).toBe(true)
    expect(checkAnswer('3；4', '答案：3；4')).toBe(true)
    expect(checkAnswer('D', '答案：B')).toBe(false)
    expect(checkAnswer('', '答案：B')).toBe(false)
  })

  it('splits analysis into collapsible steps', () => {
    const steps = splitSteps('（1）先受力分析\n（2）列牛顿第二定律\n（3）代入求解')
    expect(steps.length).toBe(3)
    expect(steps[0]).toContain('受力分析')
  })

  it('selects questions for due, new and wrong queues', () => {
    const now = '2026-12-12T10:00:00Z'
    const questions = [1, 2, 3, 4].map((id) => ({
      id,
      text: '',
      question_type: '单选题',
      difficulty: 2,
      knowledge: []
    }))
    const map = new Map([
      [1, card(1, '2026-12-12T09:00:00Z')],
      [2, card(2, '2026-12-13T09:00:00Z', 'again')],
      [3, card(3, '2026-12-10T09:00:00Z', 'again')]
    ])
    expect(selectQueue(questions, map, 'due', now)).toEqual([1, 3])
    expect(selectQueue(questions, map, 'new', now)).toEqual([4])
    expect(selectQueue(questions, map, 'wrong', now)).toEqual([2, 3])
    expect(selectQueue(questions, map, 'all', now)).toEqual([1, 2, 3, 4])
  })

  it('describes due state and picks default practice mode', () => {
    const now = '2026-12-12T10:00:00Z'
    expect(dueLabel(undefined, now)).toBe('新题')
    expect(dueLabel(card(1, '2026-12-12T09:00:00Z'), now)).toBe('待复习')
    expect(dueLabel(card(1, '2026-12-15T09:00:00Z'), now)).toBe('3 天后')
    expect(defaultMode('单选题', parseOptions('A. 甲\nB. 乙'), '题目')).toBe('choice')
    expect(defaultMode('填空题', [], '已知 ==重点==')).toBe('cloze')
    expect(defaultMode('解答题', [], '已知条件')).toBe('recall')
  })
})
