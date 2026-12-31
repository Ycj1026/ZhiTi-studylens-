import { mount, flushPromises } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { beforeEach, expect, it, vi } from 'vitest'
import { shallowReactive } from 'vue'
import JSZip from 'jszip'
import ExportDialog from '../../src/components/ExportDialog.vue'
import { state, ui } from '../../src/store'
import { repository } from '../../src/services/repository'
import { buildDraftPrompt, isAgentDraft } from '../../src/utils/agentDraft'
import { exportZip, readExportQuestions } from '../../src/utils/exporters'
import { firstMatches, indexQuestions, orderedQuestions } from '../../src/utils/questionList'
import type { Question, ExportOptions } from '../../src/types'

const draft = {
  title: '方程周练',
  subtitle: '初一',
  questionIds: [3, 1],
  format: 'zip',
  showAnswer: true,
  showNumber: true
}
function question(id: number): Question {
  return {
    id,
    paper_id: null,
    image_key: null,
    answer_image_key: null,
    regions: [],
    text: '题' + id,
    answer: '答案' + id,
    difficulty: 1,
    question_type: '选择题',
    created_at: '',
    order: id,
    knowledge: ['方程'],
    has_content: true,
    image: 'data:image/png;base64,AAAA',
    analysis: ''
  }
}
beforeEach(() => {
  state.questions = shallowReactive(Array.from({ length: 65 }, (_, i) => question(i + 1)))
  ui.exportIds = [2]
  vi.spyOn(repository, 'setSetting').mockResolvedValue()
  vi.spyOn(repository, 'getSetting').mockImplementation(async (key) =>
    key === 'export.agentDraft' ? draft : undefined
  )
})
function mountDialog() {
  return mount(ExportDialog, { global: { plugins: [createPinia()], stubs: { teleport: true, QuestionThumb: true } } })
}

it('达到候选数量上限时提前停止，按选题顺序取回摘要并跳过失效题号', () => {
  const test = vi.fn(() => true)
  expect(firstMatches(state.questions, 8, test)).toHaveLength(8)
  expect(test).toHaveBeenCalledTimes(8)
  expect(orderedQuestions([4, 99, 2], indexQuestions(state.questions)).map((q) => q.id)).toEqual([4, 2])
})
it('组卷要求仅附选择范围和版式，不带连接令牌', () => {
  const prompt = buildDraftPrompt('练习', [3, 2], 'pdf', true, false)
  expect(prompt).toContain('3, 2')
  expect(prompt).toContain('export_set_draft')
  expect(prompt).not.toContain('token')
  expect(isAgentDraft({ ...draft, questionIds: [1, 1] })).toBe(false)
  expect(isAgentDraft({ ...draft, format: 'exe' })).toBe(false)
})
it('收到草稿不覆盖已有选题，用户应用后保留题序和试卷信息', async () => {
  const w = mountDialog()
  await flushPromises()
  await w.get('[aria-expanded]').trigger('click')
  await flushPromises()
  expect(w.text()).toContain(draft.title)
  const scope = w.get('.assembly input[type=checkbox]')
  await scope.setValue(true)
  expect(w.get('.assembly .btn-primary').attributes('disabled')).toBeDefined()
  await scope.setValue(false)
  expect(ui.exportIds).toEqual([2])
  await w.get('.assembly .btn-primary').trigger('click')
  expect(ui.exportIds).toEqual([3, 1])
  expect(w.findAll('.row-text').map((n) => n.text())).toEqual(['题3', '题1'])
  expect(w.get('.format-card.active').text()).toContain('ZIP')
  expect(w.get<HTMLInputElement>('[placeholder="导出文件中的标题"]').element.value).toBe(draft.title)
  expect(w.findAll('.switch.on')).toHaveLength(3)
  w.unmount()
})
it('响应 Agent 再次提交，阻止使用已删除的题目', async () => {
  const w = mountDialog()
  await w.get('[aria-expanded]').trigger('click')
  await flushPromises()
  vi.mocked(repository.getSetting).mockResolvedValue({ ...draft, questionIds: [999] })
  ui.agentDraftVersion++
  await flushPromises()
  expect(w.get('.assembly .btn-primary').attributes('disabled')).toBeDefined()
  expect(w.text()).toContain('不在当前题库')
  w.unmount()
})
it('分页只挂载 30 道题，跨页移动与删除使用全卷序号', async () => {
  ui.exportIds = state.questions.map((q) => q.id)
  const w = mountDialog()
  await flushPromises()
  expect(w.findAll('.selected-row')).toHaveLength(30)
  await w.findAll('[title="下移"]')[29].trigger('click')
  expect(ui.exportIds[30]).toBe(30)
  expect(w.findAll('.order-badge')[0].text()).toBe('31')
  await w.findAll('[title="移出"]')[0].trigger('click')
  expect(ui.exportIds).not.toContain(30)
  w.unmount()
})
it('按顺序分批读取，首批不加载整卷', async () => {
  const read = vi.spyOn(repository, 'question').mockImplementation(async (id) => question(id))
  const source = { ids: [6, 5, 4, 3, 2, 1] }
  const stream = readExportQuestions(source, 'pdf', false)
  expect((await stream.next()).value).toEqual([0, question(6)])
  expect(read).toHaveBeenCalledTimes(4)
  expect(read).toHaveBeenCalledWith(6, 'pdf')
  const rest = []
  for await (const [, q] of stream) rest.push(q.id)
  expect(rest).toEqual([5, 4, 3, 2, 1])
})
it('ZIP 按草稿顺序生成真实清单，隐藏答案', async () => {
  vi.spyOn(repository, 'question').mockImplementation(async (id) => question(id))
  const result = await exportZip({ ids: [3, 1] }, { title: '练习', showAnswer: false } as ExportOptions)
  const zip = await JSZip.loadAsync(await result.blob.arrayBuffer())
  const manifest = JSON.parse(await zip.file('questions.json')!.async('string'))
  expect(manifest.map((q: Question) => [q.text, q.answer])).toEqual([
    ['题3', ''],
    ['题1', '']
  ])
  expect(repository.question).toHaveBeenCalledWith(3, 'zip')
})
