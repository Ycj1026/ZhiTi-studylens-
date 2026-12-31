<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ArrowLeft, ArrowRight, Check, Eye, EyeOff, Layers, RotateCcw, Sparkles, Tag, X } from 'lucide-vue-next'
import { state } from '../store'
import { repository } from '../services/repository'
import { renderMathText } from '../utils/mathText'
import { blocksToText, docToBlocks } from '../utils/contentDoc'
import { isTypingTarget } from '../utils/dom'
import { toast } from '../composables/toast'
import { practiceApi } from '../practice/api'
import { DIFFICULTY_LABELS, TYPE_BADGE_CLASS, type Question } from '../types'
import {
  buildClozeSegments,
  checkAnswer,
  defaultMode,
  dueLabel,
  extractAnswerKey,
  parseOptions,
  reviewHint,
  selectQueue,
  splitSteps
} from '../practice/scheduler'
import {
  MODE_LABELS,
  QUEUE_LABELS,
  RESULT_LABELS,
  type PracticeCardState,
  type PracticeLogItem,
  type PracticeMode,
  type PracticeQueue,
  type PracticeSummary,
  type ReviewResult
} from '../practice/types'

interface RevealStep {
  key: string
  label: string
  html?: string
  image?: string
}

const cards = ref<PracticeCardState[]>([])
const summary = ref<PracticeSummary | null>(null)
const logs = ref<PracticeLogItem[]>([])
const loading = ref(false)
const busy = ref(false)

const queue = ref<PracticeQueue>('due')
const modeChoice = ref<PracticeMode | 'auto'>('auto')
const keyword = ref('')
const questionType = ref('')
const knowledgeFilter = ref('')
const difficultyFilter = ref(0)

const sessionQueue = ref<number[]>([])
const sessionIndex = ref(0)
const current = ref<Question | null>(null)
const revealCount = ref(0)
const openBlanks = ref<Set<number>>(new Set())
const userAnswer = ref('')
const selectedOption = ref('')
const answerChecked = ref<boolean | null>(null)
const showLogs = ref(false)

function errorText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error.trim()) return error.trim()
  return fallback
}

const cardMap = computed(() => new Map(cards.value.map((card) => [card.question_id, card])))
const nowIso = computed(() => new Date().toISOString())
const knowledgeOptions = computed(() => {
  const set = new Set<string>()
  for (const q of state.questions) for (const name of q.knowledge) set.add(name)
  return [...set].sort((a, b) => a.localeCompare(b, 'zh-CN'))
})

function matchesFilters(question: {
  text: string
  knowledge: string[]
  question_type: string
  difficulty: number
}): boolean {
  const kw = keyword.value.trim().toLowerCase()
  if (kw && !question.text.toLowerCase().includes(kw)) return false
  if (questionType.value && question.question_type !== questionType.value) return false
  if (difficultyFilter.value && question.difficulty !== difficultyFilter.value) return false
  if (knowledgeFilter.value && !question.knowledge.includes(knowledgeFilter.value)) return false
  return true
}

const eligibleIds = computed(() => {
  const ids = new Set(selectQueue(state.questions, cardMap.value, queue.value, nowIso.value))
  return state.questions.filter((q) => ids.has(q.id) && matchesFilters(q)).map((q) => q.id)
})

const currentId = computed(() => sessionQueue.value[sessionIndex.value] ?? null)
const currentCard = computed(() => (currentId.value ? cardMap.value.get(currentId.value) : undefined))
const progress = computed(() =>
  sessionQueue.value.length ? Math.round((sessionIndex.value / sessionQueue.value.length) * 100) : 0
)

const displayText = computed(() => {
  const q = current.value
  if (!q) return ''
  if (q.content) {
    const text = blocksToText(docToBlocks(q.content)).trim()
    if (text) return text
  }
  return q.text || ''
})

const options = computed(() => parseOptions(displayText.value))
const effectiveMode = computed<PracticeMode>(() => {
  if (modeChoice.value !== 'auto') return modeChoice.value
  return defaultMode(current.value?.question_type ?? '', options.value, displayText.value)
})

const clozeSegments = computed(() =>
  effectiveMode.value === 'cloze' && displayText.value ? buildClozeSegments(displayText.value, 5) : []
)
const clozeCount = computed(() => clozeSegments.value.filter((segment) => segment.blank).length)

const answerText = computed(() => {
  const q = current.value
  if (!q) return ''
  if (q.answer?.trim()) return q.answer.trim()
  const blocks = q.answerBlocks ?? []
  return blocks
    .filter((block) => block.type === 'text')
    .map((block) => block.text)
    .join('\n')
    .trim()
})

const expectedAnswer = computed(
  () =>
    extractAnswerKey(answerText.value, current.value?.question_type ?? '') ||
    clozeSegments.value
      .filter((segment) => segment.blank)
      .map((segment) => segment.text)
      .join('')
)

const revealSteps = computed<RevealStep[]>(() => {
  const q = current.value
  if (!q) return []
  const steps: RevealStep[] = []
  if (answerText.value) {
    steps.push({
      key: 'answer',
      label: '参考答案',
      html: renderMathText(answerText.value)
    })
  }
  if (q.answerImage) {
    steps.push({ key: 'answer-image', label: '答案原图', image: q.answerImage })
  }
  splitSteps(q.analysis).forEach((text, index) => {
    steps.push({ key: `step-${index}`, label: `推导 ${index + 1}`, html: renderMathText(text) })
  })
  return steps
})

const allRevealed = computed(
  () => openBlanks.value.size >= clozeCount.value && revealCount.value >= revealSteps.value.length
)

function resetCardInteraction(): void {
  revealCount.value = 0
  openBlanks.value = new Set()
  userAnswer.value = ''
  selectedOption.value = ''
  answerChecked.value = null
}

function restartSession(): void {
  sessionQueue.value = [...eligibleIds.value]
  sessionIndex.value = 0
  resetCardInteraction()
}

function syncSessionWithQueue(): void {
  const eligible = new Set(eligibleIds.value)
  const kept = sessionQueue.value.filter((id, index) => eligible.has(id) && index >= sessionIndex.value)
  sessionQueue.value = [...sessionQueue.value.slice(0, sessionIndex.value), ...kept]
  if (sessionIndex.value >= sessionQueue.value.length) {
    sessionIndex.value = Math.max(0, sessionQueue.value.length - 1)
  }
}

async function loadCurrent(): Promise<void> {
  const id = currentId.value
  if (!id) {
    current.value = null
    resetCardInteraction()
    return
  }
  resetCardInteraction()
  try {
    current.value = (await repository.question(id)) ?? null
  } catch (error) {
    current.value = null
    toast(errorText(error, '题目加载失败'), 'error')
  }
}

async function refresh(): Promise<void> {
  loading.value = true
  try {
    const [allCards, stats, recentLogs] = await Promise.all([
      practiceApi.all(),
      practiceApi.summary(),
      practiceApi.logs(30)
    ])
    cards.value = allCards
    summary.value = stats
    logs.value = recentLogs
    syncSessionWithQueue()
    if (sessionQueue.value.length === 0) restartSession()
  } catch (error) {
    toast(errorText(error, '刷题进度读取失败'), 'error')
  } finally {
    loading.value = false
  }
}

function revealNext(): void {
  if (!current.value) return
  if (effectiveMode.value === 'cloze') {
    const next = clozeSegments.value.findIndex((segment, index) => segment.blank && !openBlanks.value.has(index))
    if (next >= 0) {
      const nextSet = new Set(openBlanks.value)
      nextSet.add(next)
      openBlanks.value = nextSet
      return
    }
  }
  if (revealCount.value < revealSteps.value.length) {
    revealCount.value += 1
    return
  }
  if (sessionIndex.value < sessionQueue.value.length - 1) nextQuestion()
}

function revealAll(): void {
  openBlanks.value = new Set(
    clozeSegments.value.map((_, index) => index).filter((index) => clozeSegments.value[index].blank)
  )
  revealCount.value = revealSteps.value.length
}

function coverAll(): void {
  openBlanks.value = new Set()
  revealCount.value = 0
}

function submitAnswer(): void {
  if (!current.value || answerChecked.value !== null) return
  if (effectiveMode.value === 'choice' && !selectedOption.value) return
  if (effectiveMode.value === 'cloze' && !userAnswer.value.trim()) return
  const answer = effectiveMode.value === 'choice' ? selectedOption.value : userAnswer.value.trim()
  answerChecked.value = expectedAnswer.value ? checkAnswer(answer, expectedAnswer.value) : null
  revealCount.value = Math.max(revealCount.value, 1)
}

function nextQuestion(): void {
  if (sessionIndex.value < sessionQueue.value.length - 1) sessionIndex.value += 1
}

function prevQuestion(): void {
  if (sessionIndex.value > 0) sessionIndex.value -= 1
}

async function grade(result: ReviewResult): Promise<void> {
  const id = currentId.value
  if (!id || busy.value) return
  busy.value = true
  try {
    const answer = effectiveMode.value === 'choice' ? selectedOption.value : userAnswer.value.trim()
    await practiceApi.review(id, result, effectiveMode.value, answer)
    if (result === 'again') {
      // 错题在本轮稍后重练一次，不立即重复同一张卡
      sessionQueue.value = [...sessionQueue.value, id]
    }
    sessionIndex.value += 1
    await refresh()
    window.dispatchEvent(new CustomEvent('studylens:practice-changed'))
    toast(`${RESULT_LABELS[result]} · ${reviewHint(result)}`, 'success', 2200)
  } catch (error) {
    toast(errorText(error, '保存复习结果失败'), 'error')
  } finally {
    busy.value = false
  }
}

async function resetProgress(): Promise<void> {
  const message = cards.value.length
    ? `确定清空 ${cards.value.length} 道题的复习计划与作答记录吗？题库中的题目不会被删除。`
    : '确定清空全部复习记录吗？'
  if (!window.confirm(message)) return
  try {
    await practiceApi.reset()
    await refresh()
    restartSession()
    toast('复习进度已重置', 'success')
  } catch (error) {
    toast(errorText(error, '重置失败'), 'error')
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    if (showLogs.value) showLogs.value = false
    return
  }
  if (isTypingTarget(event.target) || !current.value) return
  if (event.key === ' ' || event.code === 'Space') {
    event.preventDefault()
    revealNext()
    return
  }
  if (event.key === 'e') {
    event.preventDefault()
    revealAll()
    return
  }
  if (event.key === '1' || event.key === '2' || event.key === '3') {
    event.preventDefault()
    void grade((['again', 'hard', 'good'] as const)[Number(event.key) - 1])
    return
  }
  if (event.key === 'ArrowRight') {
    event.preventDefault()
    nextQuestion()
    return
  }
  if (event.key === 'ArrowLeft') {
    event.preventDefault()
    prevQuestion()
  }
}

watch(currentId, () => void loadCurrent(), { immediate: true })
watch([queue, keyword, questionType, knowledgeFilter, difficultyFilter], () => restartSession())

onMounted(async () => {
  window.addEventListener('keydown', onKeydown)
  await refresh()
})

onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <div class="view practice-view">
    <div class="workspace practice-main">
      <div class="practice-stats">
        <div class="stat-card">
          <div class="stat-label">待复习</div>
          <div class="stat-value">{{ summary?.due_count ?? 0 }}</div>
          <div class="stat-hint">到期需要主动回忆</div>
        </div>
        <div class="stat-card">
          <div class="stat-label">今日已刷</div>
          <div class="stat-value">{{ summary?.today_count ?? 0 }}</div>
          <div class="stat-hint">
            记住 {{ summary?.today_good ?? 0 }} · 模糊 {{ summary?.today_hard ?? 0 }} · 忘了
            {{ summary?.today_again ?? 0 }}
          </div>
        </div>
        <div class="stat-card">
          <div class="stat-label">已掌握</div>
          <div class="stat-value">{{ summary?.mastered_count ?? 0 }}</div>
          <div class="stat-hint">连续记住且间隔 ≥ 7 天</div>
        </div>
        <div class="stat-card">
          <div class="stat-label">错题重练</div>
          <div class="stat-value">{{ summary?.wrong_count ?? 0 }}</div>
          <div class="stat-hint">上次标记为「忘了」</div>
        </div>
      </div>

      <div class="card practice-toolbar">
        <div class="segmented">
          <button
            v-for="(label, key) in QUEUE_LABELS"
            :key="key"
            :class="{ active: queue === key }"
            @click="queue = key as PracticeQueue"
          >
            {{ label }}
            <span v-if="key === 'due'" class="toolbar-count">{{ summary?.due_count ?? 0 }}</span>
            <span v-else-if="key === 'new'" class="toolbar-count">{{ summary?.new_count ?? 0 }}</span>
            <span v-else-if="key === 'wrong'" class="toolbar-count">{{ summary?.wrong_count ?? 0 }}</span>
          </button>
        </div>

        <div class="toolbar-row">
          <div class="search-box">
            <input v-model="keyword" class="search-input" placeholder="搜索题干关键词…" />
            <button v-if="keyword" class="clear-btn" title="清空" @click="keyword = ''">
              <X :size="13" />
            </button>
          </div>
          <select v-model="questionType" class="select filter-select">
            <option value="">全部题型</option>
            <option v-for="type in Object.keys(TYPE_BADGE_CLASS)" :key="type" :value="type">
              {{ type }}
            </option>
          </select>
          <select v-model="knowledgeFilter" class="select filter-select">
            <option value="">全部知识点</option>
            <option v-for="name in knowledgeOptions" :key="name" :value="name">{{ name }}</option>
          </select>
          <select v-model.number="difficultyFilter" class="select filter-select">
            <option :value="0">全部难度</option>
            <option v-for="(label, level) in DIFFICULTY_LABELS" :key="level" :value="Number(level)">
              {{ label }}
            </option>
          </select>
          <select v-model="modeChoice" class="select filter-select" title="练习方式">
            <option value="auto">自动模式</option>
            <option v-for="(label, key) in MODE_LABELS" :key="key" :value="key">{{ label }}</option>
          </select>
          <button class="btn btn-sm" title="清空复习进度（保留题库）" @click="resetProgress">
            <RotateCcw :size="14" /> 重置进度
          </button>
        </div>
      </div>

      <div v-if="!current" class="card empty practice-empty">
        <Layers :size="34" class="empty-icon" />
        <div class="empty-title">{{ loading ? '正在加载刷题队列…' : '当前队列没有题目' }}</div>
        <div class="empty-desc">切换到「全部题目」或「新题」开始练习，也可以在题库中补充题目后回来。</div>
        <button v-if="!loading" class="btn btn-primary btn-sm" @click="queue = 'all'">刷全部题目</button>
      </div>

      <div v-else class="card practice-card">
        <div class="practice-card-head">
          <div class="practice-card-meta">
            <span class="badge" :class="TYPE_BADGE_CLASS[current.question_type] || 'badge-gray'">
              {{ current.question_type }}
            </span>
            <span class="badge badge-gray">{{ DIFFICULTY_LABELS[current.difficulty] || '未设置' }}</span>
            <span class="mode-pill"><Sparkles :size="12" /> {{ MODE_LABELS[effectiveMode] }}</span>
            <span class="due-pill">{{ dueLabel(currentCard, nowIso) }}</span>
          </div>
          <div class="practice-card-nav">
            <span class="session-progress-text">{{ sessionIndex + 1 }} / {{ sessionQueue.length }}</span>
            <button
              class="btn btn-sm btn-ghost"
              :disabled="sessionIndex === 0"
              title="上一题 (←)"
              @click="prevQuestion"
            >
              <ArrowLeft :size="14" />
            </button>
            <button
              class="btn btn-sm btn-ghost"
              :disabled="sessionIndex >= sessionQueue.length - 1"
              title="下一题 (→)"
              @click="nextQuestion"
            >
              <ArrowRight :size="14" />
            </button>
          </div>
        </div>
        <div class="practice-progress-track">
          <div class="practice-progress-fill" :style="{ width: `${progress}%` }" />
        </div>

        <!-- 题干区：挖空模式下按闪卡 3.0「文字挖空」逐个揭开关键短语 -->
        <div class="practice-stem">
          <div class="stem-label">题干</div>
          <template v-if="effectiveMode === 'cloze' && clozeSegments.length">
            <div class="cloze-text">
              <template v-for="segment in clozeSegments" :key="segment.key">
                <button
                  v-if="segment.blank"
                  class="cloze-blank"
                  :class="{ revealed: openBlanks.has(Number(segment.key.slice(1))) }"
                  :title="openBlanks.has(Number(segment.key.slice(1))) ? '已揭开' : '点击揭开这个空'"
                  @click="revealNext"
                >
                  <span v-if="openBlanks.has(Number(segment.key.slice(1)))" v-html="renderMathText(segment.text)" />
                  <span v-else class="cloze-blank-mask">{{
                    '\u3000'.repeat(Math.min(8, Math.max(3, Math.ceil(segment.text.length / 2))))
                  }}</span>
                </button>
                <span v-else v-html="renderMathText(segment.text)" />
              </template>
            </div>
          </template>
          <div v-else-if="current.image" class="stem-image">
            <img :src="current.image" alt="题目原图" />
          </div>
          <div v-else class="stem-text" v-html="renderMathText(displayText || current.text)" />
        </div>

        <!-- 选择/填空作答区 -->
        <div v-if="effectiveMode === 'choice' && options.length >= 2" class="practice-answer-input">
          <div class="stem-label">选择答案</div>
          <div class="choice-grid">
            <button
              v-for="option in options"
              :key="option.letter"
              class="choice-option"
              :class="{
                selected: selectedOption === option.letter,
                correct: answerChecked !== null && option.letter === expectedAnswer,
                wrong: answerChecked === false && selectedOption === option.letter && option.letter !== expectedAnswer
              }"
              :disabled="answerChecked !== null"
              @click="selectedOption = option.letter"
            >
              <span class="choice-letter">{{ option.letter }}</span>
              <span v-html="renderMathText(option.text)" />
            </button>
          </div>
        </div>

        <div v-else-if="effectiveMode === 'cloze'" class="practice-answer-input">
          <div class="stem-label">填空默写（{{ clozeCount }} 个关键空）</div>
          <div class="fill-row">
            <input
              v-model="userAnswer"
              class="input"
              placeholder="输入你的答案，多个小问用分号分隔…"
              :disabled="answerChecked !== null"
              @keydown.enter="submitAnswer"
            />
            <button
              class="btn btn-primary btn-sm"
              :disabled="answerChecked !== null || !userAnswer.trim()"
              @click="submitAnswer"
            >
              <Check :size="14" /> 提交核对
            </button>
          </div>
        </div>

        <div v-if="answerChecked !== null" class="check-result" :class="answerChecked ? 'ok' : 'bad'">
          <Check v-if="answerChecked" :size="15" />
          <X v-else :size="15" />
          <span>{{ answerChecked ? '回答正确' : `再想想，参考答案：${expectedAnswer || '见下方揭开内容'}` }}</span>
        </div>

        <!-- 正反面同屏 + 分步揭开（答案 / 解析折叠块） -->
        <div class="practice-reveal-bar">
          <button class="btn btn-sm btn-primary" @click="revealNext">
            <Eye :size="14" /> {{ allRevealed ? '下一题' : '揭开下一个' }}
            <span class="kbd">Space</span>
          </button>
          <button class="btn btn-sm btn-ghost" :disabled="allRevealed" @click="revealAll">
            全部揭开 <span class="kbd">E</span>
          </button>
          <button class="btn btn-sm btn-ghost" :disabled="revealCount === 0 && openBlanks.size === 0" @click="coverAll">
            <EyeOff :size="14" /> 盖回
          </button>
          <div class="toolbar-spacer" />
          <span class="hint">快捷键：空格揭开 · 1 忘了 · 2 模糊 · 3 记住</span>
        </div>

        <div v-if="revealSteps.length" class="reveal-stack">
          <div
            v-for="(step, index) in revealSteps"
            :key="step.key"
            class="reveal-step"
            :class="{ open: index < revealCount }"
          >
            <button class="reveal-step-head" @click="revealCount = index + 1">
              <span class="reveal-step-dot" />
              <span>{{ step.label }}</span>
              <span v-if="index >= revealCount" class="hint">点击展开</span>
            </button>
            <div v-if="index < revealCount" class="reveal-step-body">
              <div v-if="step.html" v-html="step.html" />
              <img v-if="step.image" class="reveal-answer-image" :src="step.image" alt="答案原图" />
            </div>
          </div>
        </div>

        <div class="practice-grade-bar">
          <div class="grade-hint">
            {{
              currentCard
                ? `连胜 ${currentCard.repetitions} · 间隔 ${currentCard.interval_days} 天 · 简易度 ${currentCard.ease}`
                : '首次练习这道题'
            }}
          </div>
          <div class="grade-actions">
            <button class="btn btn-grade-again" :disabled="busy" @click="grade('again')">
              1 · 忘了 <span class="grade-sub">{{ reviewHint('again') }}</span>
            </button>
            <button class="btn btn-grade-hard" :disabled="busy" @click="grade('hard')">
              2 · 模糊 <span class="grade-sub">{{ reviewHint('hard') }}</span>
            </button>
            <button class="btn btn-grade-good" :disabled="busy" @click="grade('good')">
              3 · 记住 <span class="grade-sub">{{ reviewHint('good') }}</span>
            </button>
          </div>
        </div>
      </div>
    </div>

    <aside class="inspector practice-inspector">
      <div class="section-title">记忆曲线</div>
      <p class="hint inspector-intro">
        按「忘了 / 模糊 / 记住」三档安排下次复习：记住后按 1 天 → 3 天 → 间隔 × 简易度递增，忘了则立即回到待复习队列。
      </p>
      <div class="knowledge-block">
        <div class="inspector-label"><Tag :size="13" /> 知识点角标</div>
        <div v-if="current?.knowledge.length" class="knowledge-tags">
          <span
            v-for="name in current.knowledge"
            :key="name"
            class="badge badge-teal"
            :title="`点击查看 ${name} 的题目`"
          >
            {{ name }}
          </span>
        </div>
        <div v-else class="hint">暂无标注知识点</div>
      </div>
      <div class="divider" />
      <div class="section-title">
        最近作答
        <button class="btn btn-sm btn-ghost" @click="showLogs = !showLogs">
          {{ showLogs ? '收起' : `展开 ${logs.length} 条` }}
        </button>
      </div>
      <div v-if="showLogs" class="log-list">
        <div v-if="!logs.length" class="hint">还没有作答记录</div>
        <div v-for="item in logs" :key="item.id" class="log-item">
          <span class="log-result" :class="`log-${item.result}`">{{
            RESULT_LABELS[item.result as ReviewResult] || item.result
          }}</span>
          <span class="log-text">{{
            state.questions.find((q) => q.id === item.question_id)?.text || `题目 #${item.question_id}`
          }}</span>
          <span class="log-time">{{ item.reviewed_at.slice(5, 16).replace('T', ' ') }}</span>
        </div>
      </div>
    </aside>
  </div>
</template>

<style scoped>
.practice-view {
  background: var(--zt-bg-base);
}
.practice-main {
  padding: 18px 22px 28px;
}
.practice-stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 14px;
}
.stat-card {
  background: var(--zt-bg-layer-1);
  border: 1px solid var(--zt-border-l2);
  border-radius: 16px;
  padding: 14px 16px;
}
.stat-label {
  font-size: 12px;
  color: var(--zt-label-secondary);
}
.stat-value {
  font-size: 26px;
  font-weight: 650;
  color: var(--zt-label-primary);
  line-height: 1.3;
  margin-top: 2px;
}
.stat-hint {
  font-size: 11px;
  color: var(--zt-label-tertiary);
  margin-top: 2px;
}
.practice-toolbar {
  margin-bottom: 14px;
  padding: 12px 14px;
}
.toolbar-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  margin-top: 10px;
}
.toolbar-count {
  opacity: 0.68;
  font-size: 11px;
  margin-left: 3px;
}
.filter-select {
  width: auto;
  min-width: 112px;
}
.practice-empty {
  min-height: 320px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
}
.practice-card {
  padding: 0 0 16px;
  overflow: hidden;
}
.practice-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 18px 10px;
}
.practice-card-meta,
.practice-card-nav {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.mode-pill,
.due-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  padding: 3px 9px;
  border-radius: 999px;
  color: var(--zt-label-secondary);
  background: var(--zt-bg-module-platform);
}
.due-pill {
  color: var(--zt-state-business-primary);
  background: var(--zt-state-business-tertiary);
}
.session-progress-text {
  font-size: 12px;
  color: var(--zt-label-tertiary);
  font-variant-numeric: tabular-nums;
}
.practice-progress-track {
  height: 3px;
  background: var(--zt-bg-module-platform);
}
.practice-progress-fill {
  height: 100%;
  background: var(--accent);
  transition: width 0.2s ease;
}
.practice-stem,
.practice-answer-input {
  padding: 14px 20px;
}
.stem-label {
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  color: var(--zt-label-tertiary);
  margin-bottom: 8px;
}
.stem-text,
.cloze-text {
  font-size: 15px;
  line-height: 1.85;
  color: var(--zt-label-primary);
  white-space: pre-wrap;
}
.stem-image img {
  max-width: 100%;
  border-radius: 10px;
}
.cloze-blank {
  display: inline;
  border: 0;
  padding: 0 3px;
  margin: 0 1px;
  border-radius: 6px;
  font: inherit;
  color: inherit;
  background: var(--zt-state-warn-tertiary);
  box-shadow: inset 0 -2px 0 var(--zt-state-warn);
  cursor: pointer;
}
.cloze-blank.revealed {
  background: var(--zt-state-success-tertiary);
  box-shadow: inset 0 -2px 0 var(--zt-state-success);
}
.cloze-blank-mask {
  color: transparent;
  user-select: none;
}
.choice-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.choice-option {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  text-align: left;
  padding: 10px 12px;
  border: 1px solid var(--zt-border-l3);
  border-radius: 12px;
  background: var(--zt-bg-layer-1);
  color: var(--zt-label-primary);
  cursor: pointer;
  font: inherit;
  font-size: 14px;
  line-height: 1.6;
}
.choice-option:hover:not(:disabled) {
  border-color: var(--zt-border-selected);
}
.choice-option.selected {
  border-color: var(--zt-border-selected);
  background: var(--zt-interactive-bg-hover);
}
.choice-option.correct {
  border-color: var(--zt-state-success);
  background: var(--zt-state-success-tertiary);
}
.choice-option.wrong {
  border-color: var(--zt-state-error);
  background: var(--zt-state-error-tertiary);
}
.choice-letter {
  font-weight: 650;
  color: var(--zt-state-business-primary);
}
.fill-row {
  display: flex;
  gap: 8px;
}
.fill-row .input {
  flex: 1;
}
.check-result {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 20px 10px;
  padding: 8px 12px;
  border-radius: 10px;
  font-size: 13px;
}
.check-result.ok {
  background: var(--zt-state-success-tertiary);
  color: var(--zt-state-success);
}
.check-result.bad {
  background: var(--zt-state-error-tertiary);
  color: var(--zt-state-error);
}
.practice-reveal-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 20px;
  border-top: 1px solid var(--zt-border-l2);
  border-bottom: 1px solid var(--zt-border-l2);
  background: var(--zt-bg-layer-3);
  flex-wrap: wrap;
}
.reveal-stack {
  padding: 12px 20px 4px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.reveal-step {
  border: 1px solid var(--zt-border-l2);
  border-radius: 12px;
  background: var(--zt-bg-layer-1);
}
.reveal-step-head {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border: 0;
  background: transparent;
  color: var(--zt-label-primary);
  font: inherit;
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  text-align: left;
}
.reveal-step-head .hint {
  margin-left: auto;
}
.reveal-step-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--zt-border-selected);
}
.reveal-step-body {
  padding: 0 14px 12px 26px;
  font-size: 14px;
  line-height: 1.8;
  color: var(--zt-label-primary);
}
.reveal-answer-image {
  max-width: 100%;
  border-radius: 8px;
  margin-top: 8px;
}
.practice-grade-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 20px 2px;
  flex-wrap: wrap;
}
.grade-hint {
  font-size: 12px;
  color: var(--zt-label-tertiary);
}
.grade-actions {
  display: flex;
  gap: 8px;
}
.btn-grade-again {
  background: var(--zt-state-error-tertiary);
  color: var(--zt-state-error);
}
.btn-grade-hard {
  background: var(--zt-state-warn-tertiary);
  color: var(--zt-state-warn-label);
}
.btn-grade-good {
  background: var(--zt-state-success-tertiary);
  color: var(--zt-state-success);
}
.grade-sub {
  font-size: 11px;
  opacity: 0.75;
  margin-left: 4px;
}
.practice-inspector {
  padding: 18px 16px 24px;
}
.inspector-intro {
  line-height: 1.7;
  margin: 8px 0 14px;
}
.inspector-label {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--zt-label-secondary);
  margin-bottom: 8px;
}
.knowledge-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.log-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 8px;
}
.log-item {
  display: grid;
  grid-template-columns: 34px minmax(0, 1fr);
  gap: 4px 8px;
  padding: 8px;
  border-radius: 10px;
  background: var(--zt-bg-layer-1);
  border: 1px solid var(--zt-border-l2);
  font-size: 12px;
}
.log-result {
  font-weight: 650;
  text-align: center;
  border-radius: 6px;
  padding: 2px 0;
}
.log-again {
  color: var(--zt-state-error);
  background: var(--zt-state-error-tertiary);
}
.log-hard {
  color: var(--zt-state-warn-label);
  background: var(--zt-state-warn-tertiary);
}
.log-good {
  color: var(--zt-state-success);
  background: var(--zt-state-success-tertiary);
}
.log-text {
  color: var(--zt-label-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.log-time {
  grid-column: 2;
  color: var(--zt-label-tertiary);
  font-size: 10.5px;
}
@media (max-width: 980px) {
  .practice-stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .choice-grid {
    grid-template-columns: 1fr;
  }
}
</style>
