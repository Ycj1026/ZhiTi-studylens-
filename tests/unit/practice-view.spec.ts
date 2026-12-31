import { describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'

const hoisted = vi.hoisted(() => {
  const question = {
    id: 1,
    paper_id: null,
    image_key: null,
    answer_image_key: null,
    regions: [],
    text: '已知 ==x 的值==为 ==2 或 -2==。',
    answer: '答案：2 或 -2',
    difficulty: 2,
    question_type: '填空题',
    created_at: '2026-12-12',
    order: 1,
    knowledge: ['实数'],
    has_content: false,
    analysis: '（1）两边开方\n（2）取正负两个解',
    image: '',
    content: undefined
  }
  return {
    question,
    state: { questions: [question], papers: [] },
    cards: [] as unknown[],
    summary: {
      total_questions: 1,
      due_count: 0,
      new_count: 1,
      today_count: 0,
      today_again: 0,
      today_hard: 0,
      today_good: 0,
      mastered_count: 0,
      wrong_count: 0
    },
    review: vi.fn(async () => ({
      question_id: 1,
      due_at: '2026-12-13T00:00:00Z',
      interval_days: 1,
      ease: 2.55,
      repetitions: 1,
      lapses: 0,
      last_result: 'good',
      last_reviewed_at: '2026-12-12T00:00:00Z'
    }))
  }
})

vi.mock('../../src/store', () => ({ state: hoisted.state }))
vi.mock('../../src/services/repository', () => ({
  repository: { question: vi.fn(async () => hoisted.question) }
}))
vi.mock('../../src/practice/api', () => ({
  practiceApi: {
    all: vi.fn(async () => hoisted.cards),
    summary: vi.fn(async () => hoisted.summary),
    logs: vi.fn(async () => []),
    review: hoisted.review,
    reset: vi.fn(async () => {})
  }
}))
vi.mock('../../src/composables/toast', () => ({ toast: vi.fn() }))

import PracticeView from '../../src/views/PracticeView.vue'

describe('PracticeView', () => {
  it('reveals cloze blanks one by one and records good review', async () => {
    const wrapper = mount(PracticeView)
    await flushPromises()
    await wrapper.find('.practice-empty .btn-primary').trigger('click')
    await flushPromises()

    expect(wrapper.find('.cloze-blank').exists()).toBe(true)
    expect(wrapper.findAll('.cloze-blank.revealed').length).toBe(0)

    await wrapper.find('.practice-reveal-bar .btn-primary').trigger('click')
    expect(wrapper.findAll('.cloze-blank.revealed').length).toBe(1)

    await wrapper.find('.practice-reveal-bar .btn-primary').trigger('click')
    expect(wrapper.findAll('.cloze-blank.revealed').length).toBe(2)

    await wrapper.find('.btn-grade-good').trigger('click')
    await flushPromises()
    expect(hoisted.review).toHaveBeenCalledWith(1, 'good', 'cloze', '')
    wrapper.unmount()
  })
})
