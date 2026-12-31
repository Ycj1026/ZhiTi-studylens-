<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import {
  AlertTriangle,
  ArrowRight,
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  FileText,
  Filter,
  GripVertical,
  Loader2,
  Package,
  Plus,
  RotateCcw,
  Search,
  Sparkles,
  X
} from 'lucide-vue-next'
import { exportQuestions, FORMAT_LABELS, type ExportFormat } from '../utils/exporters'
import { exportWriteFile } from '../utils/storage'
import { save } from '@tauri-apps/plugin-dialog'
import {
  aiRoute,
  batchLayout,
  beginBatchLayout,
  ensureQuestion,
  paperOf,
  questionById,
  exportIdSet,
  questionIndexInPaper,
  resetBatchLayout,
  state,
  ui,
  updateQuestion
} from '../store'
import { orderedQuestions } from '../utils/questionList'
import { questionTag } from '../utils/label'
import { recognizeQuestionLayout } from '../utils/layout'
import { buildLayoutImage } from '../utils/layoutImage'
import { toast } from '../composables/toast'
import AgentAssembly from './AgentAssembly.vue'
import type { AgentDraft } from '../utils/agentDraft'
import AppModal from '../components/AppModal.vue'
import QuestionThumb from '../components/QuestionThumb.vue'
import { useExportPreferences } from '../stores/preferences'
import {
  defaultScoreOf,
  difficultyLabel,
  typeOrder,
  type ExportOptions,
  type ExportSection,
  type QuestionSummary
} from '../types'

const emit = defineEmits<{ close: [] }>()
const preferences = useExportPreferences()
const format = computed({
  get: () => preferences.format,
  set: (value: ExportFormat) => {
    preferences.format = value
  }
})
const exporting = ref(false)
const exportingLabel = ref('')
const canCancel = ref(false)
let cancelled = false
function cancelExport() {
  if (!canCancel.value) return
  canCancel.value = false
  cancelled = true
  exportingLabel.value = '正在停止…'
}
onBeforeUnmount(cancelExport)
const dragIndex = ref<number | null>(null)
const panel = ref<'agent' | null>(null)
const showAgent = computed(() => panel.value === 'agent')
const preferencesReady = ref(false)
const mainTab = ref<'bank' | 'selected'>(ui.exportIds.length ? 'selected' : 'bank')
const bankKeyword = ref('')
const bankType = ref('')
const bankDifficulty = ref('')
const bankKnowledge = ref('')
const bankPaper = ref('')
const bankPage = ref(1)
const bankPageSize = 20
const preflightOpen = ref(false)
const missingPreviewId = ref<number | null>(null)
const contentBusyId = ref<number | null>(null)
const contentGeneratingAll = ref(false)
const contentErrors = reactive<Record<number, string>>({})
const titleEdited = ref(false)
const subtitleEdited = ref(false)

const options = reactive<ExportOptions>({
  title: '',
  subtitle: '',
  showAnswer: false,
  onePerPage: false,
  showNumber: false,
  showScore: true,
  typeScores: {},
  pageSize: 'a4',
  margin: 18,
  scale: 1,
  fileName: ''
})

// 只记住排版相关设置；标题/副标题/文件名按当前选题自动生成，避免带出上一份试卷的标题。
// watch 必须在 setup 同步顶层注册：放在 onMounted 的 await 之后会脱离组件作用域，卸载时无法销毁。
let restoringPrefs = false
watch(format, () => preferences.save())
watch(
  options,
  () => {
    if (restoringPrefs) return
    Object.assign(preferences.options, {
      showAnswer: options.showAnswer,
      onePerPage: options.onePerPage,
      showNumber: options.showNumber,
      showScore: options.showScore,
      typeScores: { ...(options.typeScores ?? {}) },
      pageSize: options.pageSize,
      margin: options.margin,
      scale: options.scale
    })
    preferences.save()
  },
  { deep: true }
)

onMounted(async () => {
  await preferences.load()
  restoringPrefs = true
  Object.assign(options, preferences.options)
  options.typeScores = { ...(preferences.options.typeScores ?? {}) }
  options.showScore = preferences.options.showScore ?? true
  await nextTick()
  restoringPrefs = false
  preferencesReady.value = true
})

function applyAgentDraft(draft: AgentDraft) {
  if (
    exporting.value ||
    contentBusy.value ||
    !preferencesReady.value ||
    draft.questionIds.some((id) => !questionById.value.has(id))
  )
    return
  ui.exportIds = [...draft.questionIds]
  page.value = 1
  dragIndex.value = null
  titleEdited.value = true
  subtitleEdited.value = true
  options.title = draft.title
  options.subtitle = draft.subtitle
  options.fileName = ''
  options.showAnswer = draft.showAnswer
  options.showNumber = draft.showNumber
  format.value = draft.format
  panel.value = null
  mainTab.value = 'selected'
  toast('已应用 Agent 草稿，可调整题序和版式后导出。', 'success')
}

onBeforeUnmount(() => preferences.flush())

const formats: { key: ExportFormat; label: string; desc: string; icon: typeof FileText }[] = [
  { key: 'pdf', label: FORMAT_LABELS.pdf, desc: '与题目文档同一套版式，公式与图形清晰', icon: FileText },
  { key: 'zip', label: FORMAT_LABELS.zip, desc: '全部题目原图 + 清单，便于归档', icon: Package }
]

const currentFormat = computed(() => formats.find((item) => item.key === format.value))

const selectedQuestions = computed(() => orderedQuestions(ui.exportIds, questionById.value))

interface TypeGroup {
  type: string
  count: number
  score: number
  total: number
}

/** 试卷结构：按题型分组统计题量、每题分值与小计 */
function groupsOf(list: QuestionSummary[]): TypeGroup[] {
  const counts = new Map<string, number>()
  for (const q of list) counts.set(q.question_type, (counts.get(q.question_type) ?? 0) + 1)
  return Array.from(counts.entries())
    .map(([type, count]) => {
      const score = scoreOf(type)
      return { type, count, score, total: count * score }
    })
    .sort((a, b) => typeOrder(a.type) - typeOrder(b.type) || a.type.localeCompare(b.type))
}

function scoreOf(type: string): number {
  const value = options.typeScores?.[type]
  return typeof value === 'number' && Number.isFinite(value) ? value : defaultScoreOf(type)
}

function setScore(type: string, value: number): void {
  const next = Number.isFinite(value) ? Math.min(200, Math.max(0, Math.round(value))) : defaultScoreOf(type)
  options.typeScores = { ...(options.typeScores ?? {}), [type]: next }
}

function onScoreInput(type: string, event: Event): void {
  const input = event.target as HTMLInputElement
  setScore(type, Number(input.value))
  input.value = String(scoreOf(type))
}

/** 题库选题的筛选项 */
const availableTypes = computed(() =>
  Array.from(new Set(state.questions.map((q) => q.question_type).filter(Boolean))).sort(
    (a, b) => typeOrder(a) - typeOrder(b) || a.localeCompare(b)
  )
)
const availablePapers = computed(() => state.papers.map((p) => p.title).filter(Boolean))
const availableKnowledges = computed(() => {
  const counts = new Map<string, number>()
  for (const q of state.questions) {
    for (const tag of q.knowledge) counts.set(tag, (counts.get(tag) ?? 0) + 1)
  }
  return Array.from(counts.entries())
    .sort((a, b) => b[1] - a[1])
    .slice(0, 200)
    .map(([tag]) => tag)
})

const bankResults = computed(() => {
  const kw = bankKeyword.value.trim().toLowerCase()
  return state.questions.filter((q) => {
    if (bankType.value && q.question_type !== bankType.value) return false
    if (bankDifficulty.value && String(q.difficulty) !== bankDifficulty.value) return false
    if (bankKnowledge.value && !q.knowledge.includes(bankKnowledge.value)) return false
    if (bankPaper.value && (paperOf(q)?.title ?? '') !== bankPaper.value) return false
    if (!kw) return true
    return [q.text, q.knowledge.join(' '), paperOf(q)?.title ?? '', q.question_type]
      .join(' ')
      .toLowerCase()
      .includes(kw)
  })
})
const bankPageCount = computed(() => Math.max(1, Math.ceil(bankResults.value.length / bankPageSize)))
const bankRows = computed(() =>
  bankResults.value.slice((bankPage.value - 1) * bankPageSize, bankPage.value * bankPageSize)
)
watch([bankKeyword, bankType, bankDifficulty, bankKnowledge, bankPaper], () => {
  bankPage.value = 1
})
watch(bankPageCount, (count) => {
  bankPage.value = Math.min(bankPage.value, count)
})

function resetFilters(): void {
  bankKeyword.value = ''
  bankType.value = ''
  bankDifficulty.value = ''
  bankKnowledge.value = ''
  bankPaper.value = ''
  bankPage.value = 1
}

const typeGroups = computed(() => groupsOf(selectedQuestions.value))
const totalScore = computed(() => typeGroups.value.reduce((sum, group) => sum + group.total, 0))

const missingQuestions = computed(() => selectedQuestions.value.filter((q) => !q.answer.trim()))
const missingContentQuestions = computed(() => selectedQuestions.value.filter((q) => !q.has_content))
// 保留全卷的序号和移动目标，只挂载当前页的卡片。
const pageSize = 30
const page = ref(1)
const area = ref<HTMLElement>()
const pageCount = computed(() => Math.max(1, Math.ceil(selectedQuestions.value.length / pageSize)))
const start = computed(() => (page.value - 1) * pageSize)
const pageRows = computed(() =>
  selectedQuestions.value.slice(start.value, start.value + pageSize).map((q, i) => ({ q, index: start.value + i }))
)
watch(pageCount, (count) => {
  page.value = Math.min(page.value, count)
})
watch(page, () => {
  if (area.value) area.value.scrollTop = 0
})
const contentLimit = ref(pageSize)
const answerLimit = ref(pageSize)
const contentBusy = computed(() => contentBusyId.value != null || contentGeneratingAll.value)
/** 排版使用宋体，缺失时提前提示，避免导出后才发现版式差异 */
const fontAvailable = computed(() => {
  if (typeof document === 'undefined' || !document.fonts) return true
  return document.fonts.check('16px "SimSun"')
})
/** PDF 需要题目文档；ZIP 直接导出原图 */
const contentRequired = computed(() => format.value !== 'zip')
const missingAnswerCount = computed(() => (options.showAnswer ? missingQuestions.value.length : 0))
const needsPreflight = computed(
  () => (contentRequired.value && missingContentQuestions.value.length > 0) || missingAnswerCount.value > 0
)

const defaultTitle = computed(() => {
  const papers = new Set(selectedQuestions.value.map((q) => q.paper_id))
  if (papers.size === 1) {
    const paper = state.papers.find((p) => p.id === selectedQuestions.value[0]?.paper_id)
    return paper?.title ?? ''
  }
  return selectedQuestions.value.length ? '题目精选卷' : ''
})

const defaultSubtitle = computed(() => {
  const papers = selectedQuestions.value.map((q) => paperOf(q)).filter(Boolean)
  const unique = Array.from(new Set(papers.map((p) => `${p!.subject} · ${p!.grade}`)))
  return unique.length === 1 ? unique[0] : ''
})

watch(
  defaultTitle,
  (value) => {
    if (!titleEdited.value) options.title = value
  },
  { immediate: true }
)

watch(
  defaultSubtitle,
  (value) => {
    if (!subtitleEdited.value) options.subtitle = value
  },
  { immediate: true }
)

function toggleAnswers() {
  options.showAnswer = !options.showAnswer
  if (options.showAnswer && needsPreflight.value) preflightOpen.value = true
}

function goToQuestion(question: QuestionSummary) {
  preflightOpen.value = false
  ui.pendingPaperId = question.id
  ui.activeQuestionId = question.id
  emit('close')
}

function addQuestion(id: number) {
  if (!exportIdSet.value.has(id)) {
    ui.exportIds.push(id)
    page.value = pageCount.value
  }
}

function removeQuestion(id: number) {
  ui.exportIds = ui.exportIds.filter((x) => x !== id)
}

function addFiltered() {
  const selected = new Set(ui.exportIds)
  let added = 0
  for (const q of bankResults.value) {
    if (selected.has(q.id)) continue
    selected.add(q.id)
    ui.exportIds.push(q.id)
    added += 1
  }
  toast(added ? `已加入 ${added} 道题目` : '筛选结果已全部在试题篮中', 'success', 1800)
}

function toggleAgent(): void {
  panel.value = showAgent.value ? null : 'agent'
}

function clearAll() {
  ui.exportIds = []
}

function move(index: number, delta: number) {
  const target = index + delta
  if (target < 0 || target >= ui.exportIds.length) return
  const list = [...ui.exportIds]
  const [item] = list.splice(index, 1)
  list.splice(target, 0, item)
  ui.exportIds = list
  page.value = Math.floor(target / pageSize) + 1
}

function onDragStart(index: number) {
  dragIndex.value = index
}

function onDrop(index: number) {
  if (dragIndex.value == null || dragIndex.value === index) {
    dragIndex.value = null
    return
  }
  const list = [...ui.exportIds]
  const [item] = list.splice(dragIndex.value, 1)
  list.splice(index, 0, item)
  ui.exportIds = list
  dragIndex.value = null
}

async function doExport() {
  if (!selectedQuestions.value.length) {
    toast('请先选择需要导出的题目', 'warning')
    return
  }
  if (needsPreflight.value) {
    preflightOpen.value = true
    return
  }
  await runExport(selectedQuestions.value)
}

async function runExport(list: QuestionSummary[]) {
  if (exporting.value) return
  exporting.value = true
  canCancel.value = true
  cancelled = false
  exportingLabel.value = '正在准备题目…'
  try {
    const selectedFormat = format.value
    // 参考学科网「分题型编排」：开启后按 选择 → 判断 → 填空 → 解答 … 的顺序重新编排题序
    const orderedList = options.showScore
      ? [...list].sort((a, b) => typeOrder(a.question_type) - typeOrder(b.question_type))
      : list
    const ids = orderedList.map((q) => q.id)
    const sections: ExportSection[] | undefined = options.showScore
      ? groupsOf(orderedList).map((group) => ({ type: group.type, count: group.count, score: group.score }))
      : undefined
    const finalOptions: ExportOptions = {
      ...options,
      typeScores: { ...(options.typeScores ?? {}) },
      sections,
      title: options.title || '试卷',
      fileName: options.fileName || options.title || '试卷'
    }
    const { blob, filename, warnings } = await exportQuestions(
      selectedFormat,
      { ids },
      finalOptions,
      ({ done, total }) => {
        if (cancelled) throw new Error('已取消导出')
        exportingLabel.value = `正在${selectedFormat === 'zip' ? '打包' : '排版'}第 ${Math.min(done + 1, total)}/${total} 题…`
      }
    )
    if (cancelled) return
    canCancel.value = false
    exportingLabel.value = '请选择保存位置…'
    const ext = filename.split('.').pop()?.toLowerCase() || 'pdf'
    const path = await save({
      defaultPath: filename,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }]
    })
    if (!path) return
    exportingLabel.value = '正在写入文件…'
    await exportWriteFile(path, blob)
    toast(`已导出到：${path}`, 'success', 5000)
    if (warnings.length) {
      const detail = warnings.slice(0, 2).join('；')
      toast(warnings.length > 2 ? `${detail} 等 ${warnings.length} 条提示` : detail, 'warning', 6200)
    }
  } catch (error) {
    if (!cancelled) toast('导出失败：' + (error instanceof Error ? error.message : String(error)), 'error', 5200)
  } finally {
    exporting.value = false
    canCancel.value = false
    exportingLabel.value = ''
  }
}

async function generateContent(question: QuestionSummary, fromBatch = false): Promise<void> {
  const route = aiRoute()
  if (!route) {
    toast('请先在「设置」里添加服务商并填写密钥', 'warning', 5200)
    return
  }
  // 与后台批量识别互斥，避免两条 AI 流水线同时处理同一题（重复扣费且互相覆盖）
  if (!fromBatch && batchLayout.running) {
    toast('后台批量任务正在进行，请等待完成或停止后再生成', 'warning')
    return
  }
  contentBusyId.value = question.id
  delete contentErrors[question.id]
  try {
    const full = await ensureQuestion(question.id)
    if (!full) throw new Error('题目已不存在，请刷新题库')
    const image = await buildLayoutImage(full)
    const result = await recognizeQuestionLayout(route, image)
    await updateQuestion(question.id, { content: result.content, text: result.text })
    toast(`题目文档已生成：${result.mathCount} 个公式、${result.figureCount} 个图形`, 'success', 3800)
  } catch (error) {
    contentErrors[question.id] = (error as Error).message || '生成失败'
    toast('题目文档生成失败：' + contentErrors[question.id], 'error', 6200)
  } finally {
    contentBusyId.value = null
  }
}

async function generateAllContent() {
  if (!aiRoute()) {
    toast('请先在「设置」里添加服务商并填写密钥', 'warning', 5200)
    return
  }
  if (batchLayout.running) {
    toast('后台批量任务正在进行，请等待完成或停止后再生成', 'warning')
    return
  }
  const targets = [...missingContentQuestions.value]
  if (!targets.length) return
  // 注册为批量任务：题库工具栏可见进度、可停止，且与「一键识别」互斥
  const runId = beginBatchLayout(targets.length)
  contentGeneratingAll.value = true
  try {
    let done = 0
    for (const question of targets) {
      if (!batchLayout.running || batchLayout.runId !== runId || batchLayout.stopping) break
      batchLayout.current = `${questionTag(paperOf(question)?.subject, questionIndexInPaper(question))} · 生成题目文档`
      await generateContent(question, true)
      done += 1
      batchLayout.done = done
    }
    if (!missingContentQuestions.value.length) toast('全部题目文档已生成', 'success', 3000)
  } finally {
    contentGeneratingAll.value = false
    if (batchLayout.runId === runId) resetBatchLayout()
  }
}

async function exportWithAvailableContent() {
  const list = contentRequired.value
    ? selectedQuestions.value.filter((question) => question.has_content)
    : selectedQuestions.value
  if (!list.length) {
    toast('没有可导出的题目', 'warning')
    return
  }
  const skipped = selectedQuestions.value.length - list.length
  preflightOpen.value = false
  if (skipped) toast(`已跳过 ${skipped} 道未生成题目文档的题`, 'warning', 4200)
  await runExport(list)
}
</script>

<template>
  <AppModal title="导出设置" :width="1080" :z-index="1060" @close="!exporting && emit('close')">
    <div class="export-dialog">
      <div class="export-main" :inert="exporting">
        <div class="export-toolbar">
          <div class="quiz-tabs">
            <button class="quiz-tab" :class="{ active: mainTab === 'bank' }" @click="mainTab = 'bank'">题库选题</button>
            <button class="quiz-tab" :class="{ active: mainTab === 'selected' }" @click="mainTab = 'selected'">
              试题篮 <span class="tab-count">{{ selectedQuestions.length }}</span>
            </button>
          </div>
          <span class="hint"
            >已选 <strong style="color: var(--text)">{{ selectedQuestions.length }}</strong> 题 · 总分
            {{ totalScore }} 分</span
          >
          <div class="toolbar-spacer" />
          <button
            class="btn btn-sm"
            :class="{ 'btn-primary': showAgent }"
            :aria-expanded="showAgent"
            @click="toggleAgent"
          >
            <Sparkles :size="13" /> Agent 组卷
          </button>
        </div>

        <AgentAssembly
          v-if="showAgent"
          :format="format"
          :show-answer="options.showAnswer"
          :show-number="options.showNumber"
          :busy="exporting || contentBusy || !preferencesReady"
          @apply="applyAgentDraft"
        />

        <template v-if="mainTab === 'bank'">
          <div class="bank-filters">
            <div class="search-box bank-search">
              <Search
                :size="14"
                style="position: absolute; left: 10px; top: 50%; transform: translateY(-50%); color: var(--text-3)"
              />
              <input
                v-model="bankKeyword"
                class="input"
                style="padding-left: 30px"
                placeholder="搜索题干、知识点、试卷…"
              />
            </div>
            <select v-model="bankType" class="select" title="题型">
              <option value="">全部题型</option>
              <option v-for="type in availableTypes" :key="type" :value="type">{{ type }}</option>
            </select>
            <select v-model="bankDifficulty" class="select" title="难度">
              <option value="">全部难度</option>
              <option v-for="d in [1, 2, 3, 4, 5]" :key="d" :value="String(d)">{{ difficultyLabel(d) }}</option>
            </select>
            <select v-model="bankKnowledge" class="select" title="知识点">
              <option value="">全部知识点</option>
              <option v-for="tag in availableKnowledges" :key="tag" :value="tag">{{ tag }}</option>
            </select>
            <select v-model="bankPaper" class="select" title="来源试卷">
              <option value="">全部试卷</option>
              <option v-for="title in availablePapers" :key="title" :value="title">{{ title }}</option>
            </select>
            <button class="btn btn-sm btn-ghost" title="重置筛选" @click="resetFilters">
              <RotateCcw :size="13" />
            </button>
          </div>

          <div class="bank-bar">
            <span class="hint">
              筛选到 <strong style="color: var(--text)">{{ bankResults.length }}</strong> 道题
            </span>
            <div class="toolbar-spacer" />
            <button class="btn btn-sm" :disabled="!bankResults.length" @click="addFiltered">
              <Plus :size="13" /> 加入全部筛选结果
            </button>
            <button v-if="ui.exportIds.length" class="btn btn-ghost btn-sm" @click="clearAll">清空试题篮</button>
          </div>

          <div class="selected-area">
            <div v-if="!bankResults.length" class="empty">
              <div class="empty-icon"><Filter :size="24" /></div>
              <div class="empty-title">没有符合条件的题目</div>
              <div class="empty-desc">调整筛选条件，或先在题库 / StudyLens 共享题库导入更多题目。</div>
            </div>
            <template v-else>
              <div class="bank-list">
                <div v-for="q in bankRows" :key="q.id" class="bank-row">
                  <div class="thumb"><QuestionThumb :question="q" /></div>
                  <div style="flex: 1; min-width: 0">
                    <div class="row-text">{{ q.text || '（暂无题干文字）' }}</div>
                    <div class="row-meta">
                      <span class="badge badge-gray">{{ q.question_type }}</span>
                      <span class="hint" style="font-size: 11px">
                        {{ difficultyLabel(q.difficulty) }} · {{ scoreOf(q.question_type) }} 分
                      </span>
                      <span v-if="q.knowledge.length" class="hint" style="font-size: 11px"
                        >· {{ q.knowledge.slice(0, 2).join(' / ') }}</span
                      >
                      <span class="hint" style="font-size: 11px">· {{ paperOf(q)?.title }}</span>
                    </div>
                  </div>
                  <button v-if="exportIdSet.has(q.id)" class="btn btn-sm" @click="removeQuestion(q.id)">
                    <Check :size="12" /> 已选
                  </button>
                  <button v-else class="btn btn-sm btn-primary" @click="addQuestion(q.id)">
                    <Plus :size="12" /> 加入
                  </button>
                </div>
              </div>
              <div v-if="bankPageCount > 1" class="bank-pager">
                <button class="btn btn-sm" :disabled="bankPage === 1" @click="bankPage--">上一页</button>
                <span class="hint">{{ bankPage }} / {{ bankPageCount }}</span>
                <button class="btn btn-sm" :disabled="bankPage === bankPageCount" @click="bankPage++">下一页</button>
              </div>
            </template>
          </div>
        </template>

        <div v-else ref="area" class="selected-area">
          <div v-if="!selectedQuestions.length" class="empty">
            <div class="empty-icon"><Package :size="24" /></div>
            <div class="empty-title">试题篮还是空的</div>
            <div class="empty-desc">到「题库选题」按题型、难度、知识点筛选后加入题目，或用上方「Agent 组卷」。</div>
            <div style="display: flex; gap: 8px; margin-top: 6px">
              <button class="btn" @click="mainTab = 'bank'"><Plus :size="14" /> 去题库选题</button>
            </div>
          </div>

          <template v-else>
            <div class="selected-head">
              <div class="hint">
                拖动左侧手柄调整顺序。已选 {{ selectedQuestions.length }} 题 · 总分 {{ totalScore }} 分
              </div>
              <div v-if="pageCount > 1" class="hint">
                <button class="btn btn-sm" :disabled="page === 1" @click="page--">上一页</button>
                {{ page }} / {{ pageCount }}
                <button class="btn btn-sm" :disabled="page === pageCount" @click="page++">下一页</button>
              </div>
            </div>
            <div class="selected-list">
              <div
                v-for="{ q, index } in pageRows"
                :key="q.id"
                class="selected-row"
                :class="{ dragging: dragIndex === index }"
                draggable="true"
                @dragstart="onDragStart(index)"
                @dragover.prevent
                @drop.prevent="onDrop(index)"
                @dragend="dragIndex = null"
              >
                <div class="drag-handle"><GripVertical :size="15" /></div>
                <div class="order-badge">{{ index + 1 }}</div>
                <div class="thumb"><QuestionThumb :question="q" /></div>
                <div style="flex: 1; min-width: 0">
                  <div class="row-text">{{ q.text || '（暂无题干文字，可在题库中生成题目文档）' }}</div>
                  <div class="row-meta">
                    <span class="badge badge-gray">{{ q.question_type }}</span>
                    <span class="hint" style="font-size: 11px">{{ difficultyLabel(q.difficulty) }}</span>
                    <span class="hint" style="font-size: 11px">· {{ scoreOf(q.question_type) }} 分</span>
                    <span v-if="q.knowledge.length" class="hint" style="font-size: 11px"
                      >· {{ q.knowledge.slice(0, 2).join(' / ') }}</span
                    >
                    <span class="hint" style="font-size: 11px">· {{ paperOf(q)?.title }}</span>
                  </div>
                </div>
                <div class="row-actions">
                  <button class="btn btn-ghost btn-icon" title="上移" :disabled="index === 0" @click="move(index, -1)">
                    <ChevronUp :size="14" />
                  </button>
                  <button
                    class="btn btn-ghost btn-icon"
                    title="下移"
                    :disabled="index === selectedQuestions.length - 1"
                    @click="move(index, 1)"
                  >
                    <ChevronDown :size="14" />
                  </button>
                  <button class="btn btn-ghost btn-icon" title="移出" @click="removeQuestion(q.id)">
                    <X :size="14" />
                  </button>
                </div>
              </div>
            </div>
          </template>
        </div>
      </div>

      <aside class="export-side">
        <div class="export-side-body" :inert="exporting">
          <div class="side-group">
            <div class="section-title">导出格式</div>
            <div class="format-grid">
              <button
                v-for="item in formats"
                :key="item.key"
                class="format-card"
                :class="{ active: format === item.key }"
                @click="format = item.key"
              >
                <div class="format-icon"><component :is="item.icon" :size="18" /></div>
                <div class="format-title">{{ item.label }}</div>
                <span v-if="format === item.key" class="format-check"><Check :size="11" /></span>
              </button>
            </div>
            <div class="hint format-desc">{{ currentFormat?.desc }}</div>
          </div>

          <div class="side-group">
            <div class="section-title">试卷信息</div>
            <div class="field">
              <label class="label">试卷标题</label>
              <input v-model="options.title" class="input" placeholder="导出文件中的标题" @input="titleEdited = true" />
            </div>
            <div class="field">
              <label class="label">副标题 / 说明</label>
              <input
                v-model="options.subtitle"
                class="input"
                placeholder="例如：初三物理 · 第一轮复习"
                @input="subtitleEdited = true"
              />
            </div>
            <div class="field">
              <label class="label">文件名</label>
              <input v-model="options.fileName" class="input" placeholder="默认与标题一致" />
            </div>
          </div>

          <div class="side-group">
            <div class="section-title">试卷结构</div>
            <div class="paper-stats">
              <div>
                <strong>{{ selectedQuestions.length }}</strong><span>题量</span>
              </div>
              <div>
                <strong>{{ totalScore }}</strong><span>总分</span>
              </div>
              <div>
                <strong>{{ typeGroups.length }}</strong><span>题型</span>
              </div>
            </div>
            <div v-if="!typeGroups.length" class="hint">从左侧题库选题后，这里按题型汇总题量与分值。</div>
            <div v-else class="type-structure">
              <div v-for="group in typeGroups" :key="group.type" class="type-row">
                <span class="type-name">{{ group.type }}</span>
                <span class="type-count">{{ group.count }} 题 ×</span>
                <input
                  class="input score-input"
                  type="number"
                  min="0"
                  max="200"
                  step="1"
                  :value="group.score"
                  :aria-label="group.type + '每题分值'"
                  @change="onScoreInput(group.type, $event)"
                />
                <span class="type-total">= {{ group.total }} 分</span>
              </div>
            </div>
            <div class="hint" style="margin-top: 8px; line-height: 1.6">
              开启下方「分题型编排」后，导出的试卷按题型分段并标注每题分值。
            </div>
          </div>

          <div class="side-group">
            <div class="section-title">版式</div>
            <div class="switch-row">
              <div>
                分题型编排
                <div class="hint" style="margin-top: 2px">按题型分段，段首标注题量与每题分值（学科网样式）</div>
              </div>
              <button
                class="switch"
                :class="{ on: options.showScore }"
                @click="options.showScore = !options.showScore"
              />
            </div>
            <div class="switch-row">
              <div>
                包含参考答案
                <div class="hint" style="margin-top: 2px">
                  {{ format === 'zip' ? '答案写入题目清单' : '答案显示在每题下方' }}
                </div>
              </div>
              <button class="switch" :class="{ on: options.showAnswer }" @click="toggleAnswers()" />
            </div>
            <div class="switch-row">
              <div>
                每题独立一页
                <div class="hint" style="margin-top: 2px">否则多题连排</div>
              </div>
              <button
                class="switch"
                :class="{ on: options.onePerPage }"
                @click="options.onePerPage = !options.onePerPage"
              />
            </div>
            <div class="switch-row">
              <div>
                新加题目编号
                <div class="hint" style="margin-top: 2px">题目无编号可勾选</div>
              </div>
              <button
                class="switch"
                :class="{ on: options.showNumber }"
                @click="options.showNumber = !options.showNumber"
              />
            </div>

            <div class="row-2" style="margin-top: 12px">
              <div class="field">
                <label class="label">纸张</label>
                <select v-model="options.pageSize" class="select">
                  <option value="a4">A4</option>
                  <option value="letter">Letter</option>
                </select>
              </div>
              <div class="field">
                <label class="label">页边距 · {{ options.margin }} mm</label>
                <input
                  v-model.number="options.margin"
                  type="range"
                  min="8"
                  max="30"
                  step="2"
                  style="width: 100%; accent-color: var(--accent)"
                />
              </div>
            </div>

            <div class="field">
              <label class="label"
                >{{ format === 'zip' ? '题目图片宽度' : '题目内容宽度' }} ·
                {{ Math.round(options.scale * 100) }}%</label
              >
              <input
                v-model.number="options.scale"
                type="range"
                min="0.6"
                max="1"
                step="0.05"
                style="width: 100%; accent-color: var(--accent)"
              />
            </div>
          </div>
        </div>

        <div class="export-side-foot">
          <button
            class="btn btn-primary btn-lg"
            style="width: 100%"
            :disabled="!selectedQuestions.length || exporting"
            @click="doExport"
          >
            <Loader2 v-if="exporting" :size="16" class="spin" />
            <Download v-else :size="16" />
            {{ exporting ? '正在导出…' : `导出 ${selectedQuestions.length} 道题` }}
          </button>
          <div v-if="exporting" class="hint" style="text-align: center; margin-top: 8px">
            {{ exportingLabel }}
            <button v-if="canCancel" class="btn btn-sm btn-ghost" @click="cancelExport">停止导出</button>
          </div>

          <div v-if="format !== 'zip' && missingContentQuestions.length" class="export-warning">
            <AlertTriangle :size="13" /> {{ missingContentQuestions.length }} 道题未生成题目文档。
          </div>

          <div v-if="!fontAvailable" class="export-warning">
            <AlertTriangle :size="13" /> 未检测到宋体，版式可能与预览不同。
          </div>

          <div v-if="selectedQuestions.length > 100" class="export-warning">
            <AlertTriangle :size="13" /> 题目超过 100 道，导出可能较慢。
          </div>

          <div class="hint" style="margin-top: 10px; line-height: 1.7">
            PDF 与题目文档同一套版式（文字不可选中）；ZIP 导出题目原图。
          </div>
        </div>
      </aside>
    </div>
  </AppModal>

  <AppModal v-if="preflightOpen" title="导出前检查" :width="720" :z-index="1070" @close="preflightOpen = false">
    <template #description>
      已选 {{ selectedQuestions.length }} 道题。缺少题目文档的题可在下方生成，或跳过继续导出。
    </template>

    <div v-if="!fontAvailable" class="export-warning">
      <AlertTriangle :size="13" /> 未检测到宋体，版式可能与预览不同。
    </div>

    <section v-if="contentRequired" class="preflight-section">
      <div class="preflight-head">
        <div>
          <strong>题目文档</strong>
          <span class="hint" style="margin-left: 6px">
            {{ missingContentQuestions.length ? `${missingContentQuestions.length} 道未生成` : '全部已生成' }}
          </span>
        </div>
        <button
          v-if="missingContentQuestions.length"
          class="btn btn-sm"
          :disabled="contentBusy"
          @click="generateAllContent"
        >
          <Loader2 v-if="contentGeneratingAll" :size="12" class="spin" />
          <Sparkles v-else :size="12" /> 全部生成
        </button>
      </div>

      <div v-if="!missingContentQuestions.length" class="content-missing-empty">
        <Check :size="18" /> 所有题目文档已生成，可以继续导出。
      </div>

      <div v-else class="missing-list">
        <div v-for="q in missingContentQuestions.slice(0, contentLimit)" :key="q.id" class="missing-row">
          <div class="missing-head">
            <button
              class="missing-thumb"
              title="查看题目图片"
              @click="missingPreviewId = missingPreviewId === q.id ? null : q.id"
            >
              <QuestionThumb :question="q" />
            </button>
            <div style="flex: 1; min-width: 0">
              <div class="missing-text">{{ q.text || '（暂无题干文字，建议先在题库生成题目文档）' }}</div>
              <div class="hint" style="font-size: 11px">{{ q.question_type }} · {{ paperOf(q)?.title }}</div>
              <div v-if="contentErrors[q.id]" class="content-missing-error">{{ contentErrors[q.id] }}</div>
            </div>
            <button class="btn btn-sm" :disabled="contentBusy || !q.image_key" @click="generateContent(q)">
              <Loader2 v-if="contentBusyId === q.id" :size="12" class="spin" />
              <Sparkles v-else :size="12" /> {{ contentErrors[q.id] ? '重试' : 'AI 生成' }}
            </button>
          </div>
          <QuestionThumb v-if="missingPreviewId === q.id" class="missing-preview" :question="q" />
        </div>
        <button
          v-if="missingContentQuestions.length > contentLimit"
          class="btn btn-sm"
          @click="contentLimit += pageSize"
        >
          显示更多
        </button>
      </div>
    </section>

    <section v-if="options.showAnswer" class="preflight-section">
      <div class="preflight-head">
        <div>
          <strong>参考答案</strong>
          <span class="hint" style="margin-left: 6px">
            {{ missingQuestions.length ? `${missingQuestions.length} 道为空，导出时会跳过` : '全部已填写' }}
          </span>
        </div>
      </div>

      <div v-if="!missingQuestions.length" class="content-missing-empty">
        <Check :size="18" /> 所有题目都有参考答案。
      </div>

      <div v-else class="missing-list">
        <div v-for="q in missingQuestions.slice(0, answerLimit)" :key="q.id" class="missing-row">
          <div class="missing-head">
            <button
              class="missing-thumb"
              title="查看题目图片"
              @click="missingPreviewId = missingPreviewId === q.id ? null : q.id"
            >
              <QuestionThumb :question="q" />
            </button>
            <div style="flex: 1; min-width: 0">
              <div class="missing-text">{{ q.text || '（暂无题干文字）' }}</div>
              <div class="hint" style="font-size: 11px">{{ q.question_type }} · {{ paperOf(q)?.title }}</div>
            </div>
            <button class="btn btn-sm" @click="goToQuestion(q)"><ArrowRight :size="12" /> 去查看</button>
          </div>
          <QuestionThumb v-if="missingPreviewId === q.id" class="missing-preview" :question="q" />
        </div>
        <button v-if="missingQuestions.length > answerLimit" class="btn btn-sm" @click="answerLimit += pageSize">
          显示更多
        </button>
      </div>
    </section>

    <template #actions>
      <button class="btn" @click="preflightOpen = false">取消</button>
      <button class="btn btn-primary" :disabled="contentBusy" @click="exportWithAvailableContent">
        {{
          contentRequired && missingContentQuestions.length
            ? `跳过 ${missingContentQuestions.length} 道并导出`
            : `继续导出（${selectedQuestions.length} 题）`
        }}
      </button>
    </template>
  </AppModal>
</template>

<style scoped>
.export-dialog {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 340px;
  gap: 18px;
  height: min(76vh, 700px);
}
.export-side {
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding-left: 18px;
  border-left: 1px solid var(--border);
}
.export-side-body {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding-right: 4px;
}
.export-side-foot {
  flex-shrink: 0;
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px solid var(--border);
}
.side-group + .side-group {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px dashed var(--border);
}
.side-group .section-title {
  margin-bottom: 10px;
}
.export-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.export-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 16px;
  background: #fff;
  border-bottom: 1px solid var(--border);
  flex-wrap: wrap;
}
.quiz-tabs {
  display: flex;
  gap: 2px;
  padding: 2px;
  border-radius: 8px;
  background: #f1f3fa;
}
.quiz-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 12px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--text-2);
  font-size: 12.5px;
  font-weight: 500;
}
.quiz-tab.active {
  background: #fff;
  color: var(--accent-dark);
  box-shadow: 0 1px 3px rgba(22, 28, 45, 0.1);
}
.tab-count {
  display: inline-grid;
  place-items: center;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent-dark);
  font-size: 11px;
  font-weight: 700;
}
.bank-filters {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 10px 16px;
  background: #fff;
  border-bottom: 1px solid var(--border);
}
.bank-search {
  flex: 1 1 200px;
  min-width: 180px;
}
.bank-filters .select {
  width: auto;
  min-width: 92px;
  max-width: 150px;
  height: 32px;
  padding: 4px 8px;
  font-size: 12.5px;
}
.bank-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 18px;
  background: #fff;
  border-bottom: 1px solid var(--border);
}
.bank-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.bank-row {
  display: flex;
  align-items: center;
  gap: 9px;
  background: #fff;
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 8px;
  transition:
    box-shadow 0.15s,
    border-color 0.15s;
}
.bank-row:hover {
  border-color: #c9cdf5;
  box-shadow: 0 3px 12px rgba(22, 28, 45, 0.06);
}
.bank-pager {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  margin-top: 14px;
}
.paper-stats {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
  margin-bottom: 10px;
}
.paper-stats > div {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 8px 4px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: #fff;
}
.paper-stats strong {
  font-size: 16px;
  line-height: 1.2;
  color: var(--text);
}
.paper-stats span {
  font-size: 11px;
  color: var(--text-3);
}
.type-structure {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.type-row {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
}
.type-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-2);
}
.type-count {
  flex: none;
  font-size: 11px;
  color: var(--text-3);
}
.score-input {
  flex: none;
  width: 52px;
  height: 26px;
  padding: 2px 4px;
  text-align: center;
  font-size: 12px;
}
.type-total {
  flex: none;
  width: 46px;
  text-align: right;
  font-size: 11px;
  color: var(--text-2);
}
.selected-area {
  flex: 1;
  overflow: auto;
  padding: 14px 18px 28px;
  display: flex;
  flex-direction: column;
}
.selected-head {
  position: sticky;
  top: -14px;
  z-index: 1;
  background: white;
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
  padding: 0 2px;
}
.selected-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.selected-row {
  display: flex;
  align-items: center;
  gap: 8px;
  background: #fff;
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 8px;
  transition:
    box-shadow 0.15s,
    border 0.15s,
    opacity 0.15s;
}
.selected-row:hover {
  border-color: #c9cdf5;
  box-shadow: 0 3px 12px rgba(22, 28, 45, 0.06);
}
.selected-row.dragging {
  opacity: 0.45;
}
.drag-handle {
  color: #b9c0cf;
  cursor: grab;
  display: grid;
  place-items: center;
  padding: 2px;
}
.order-badge {
  width: 24px;
  height: 24px;
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent-dark);
  font-size: 11.5px;
  font-weight: 700;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}
.thumb {
  width: 48px;
  height: 54px;
  border-radius: 5px;
  overflow: hidden;
  background: #f5f6fb;
  border: 1px solid var(--border);
  flex-shrink: 0;
}
.thumb img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  object-position: center;
}
.row-text {
  font-size: 12.5px;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.row-meta {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 4px;
  flex-wrap: wrap;
}
.row-actions {
  display: flex;
  gap: 0;
  opacity: 0.5;
  transition: opacity 0.15s;
}
.selected-row:hover .row-actions {
  opacity: 1;
}
.format-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.format-card {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  text-align: center;
  border: 1px solid var(--border);
  background: #fff;
  border-radius: 10px;
  padding: 12px 6px 10px;
  transition: all 0.15s;
}
.format-card:hover {
  border-color: #c9cdf5;
  background: #fafbff;
}
.format-card.active {
  border-color: #8b84f2;
  background: #f6f5ff;
  box-shadow: 0 0 0 2px rgba(99, 102, 241, 0.1);
}
.format-icon {
  width: 34px;
  height: 34px;
  border-radius: 9px;
  background: #f1f3fa;
  color: #5a6478;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}
.format-card.active .format-icon {
  background: #e6e4ff;
  color: #4f46e5;
}
.format-title {
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.3;
}
.format-desc {
  margin-top: 8px;
  line-height: 1.6;
}
.format-check {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  background: var(--accent);
  color: #fff;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}
.export-warning {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 10px;
  padding: 8px 10px;
  background: var(--warning-soft);
  border: 1px solid #f2dfba;
  border-radius: 8px;
  font-size: 11.5px;
  color: #92400e;
}
.search-box {
  position: relative;
}
.spin {
  animation: spin 0.8s linear infinite;
}
.missing-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-height: 56vh;
  overflow: auto;
  padding-right: 2px;
}
.missing-row {
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 10px;
  background: #fff;
}
.missing-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  margin-bottom: 8px;
}
.missing-thumb {
  width: 48px;
  height: 54px;
  border-radius: 5px;
  overflow: hidden;
  background: #f5f6fb;
  border: 1px solid var(--border);
  flex-shrink: 0;
  padding: 0;
  cursor: zoom-in;
}
.missing-thumb img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  object-position: center;
}
.missing-text {
  font-size: 12.5px;
  color: var(--text);
  line-height: 1.6;
  display: -webkit-box;
  -webkit-line-clamp: 3;
  line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.missing-preview {
  display: block;
  width: 100%;
  max-height: 320px;
  object-fit: contain;
  margin-bottom: 8px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: #f8f9fc;
}
.content-missing-empty {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 14px;
  border: 1px solid #bbf7d0;
  border-radius: 10px;
  background: #ecfdf5;
  color: #166534;
  font-size: 12.5px;
}
.content-missing-error {
  margin-top: 4px;
  color: #b91c1c;
  font-size: 11px;
  line-height: 1.5;
  word-break: break-word;
}
.preflight-section {
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px dashed var(--border);
}
.preflight-section:first-of-type {
  margin-top: 0;
  padding-top: 0;
  border-top: 0;
}
.preflight-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 8px;
}
.preflight-head strong {
  font-size: 13px;
}
</style>
