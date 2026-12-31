import type { PracticeCardState, PracticeMode, PracticeQueue, ReviewResult } from './types'

/** 挖空片段：blank=true 表示被马克笔遮挡，点击或按空格可揭开 */
export interface ClozeSegment {
  key: string
  text: string
  blank: boolean
}

export interface ChoiceOption {
  letter: string
  text: string
}

const FORMULA_TOKEN = /\$\$[\s\S]+?\$\$|\$[^$\n]+?\$|\\\[[\s\S]+?\\\]|\\\([\s\S]+?\\\)/g
const CLAUSE_SPLIT = /[，。；、！？\n,;!?]+/
const OPTION_LINE = /^\s*([A-F])[.、．:：)）]\s*(.+)$/
const ANSWER_LABEL = /(?:参考)?答案\s*[：:]\s*|正确答案\s*[：:]\s*/g

/** 把题干切成「公式原子 / 普通文本」两类 token，避免挖空把一个 $...$ 公式劈成两半 */
function tokenize(text: string): { text: string; formula: boolean }[] {
  const out: { text: string; formula: boolean }[] = []
  let cursor = 0
  for (const match of text.matchAll(FORMULA_TOKEN)) {
    const start = match.index ?? 0
    if (start > cursor) out.push({ text: text.slice(cursor, start), formula: false })
    out.push({ text: match[0], formula: true })
    cursor = start + match[0].length
  }
  if (cursor < text.length) out.push({ text: text.slice(cursor), formula: false })
  return out
}

/**
 * 生成挖空段落（借鉴闪卡 3.0「文字挖空 / 填空练习」）：
 * - 优先识别 `==重点内容==` 标记，自动转为挖空；
 * - 未标记时按语义分句，均匀挑选 3~6 个关键短句（不超过 maxBlanks）；
 * - 公式按整体保留，不会被切成残缺 LaTeX。
 */
export function buildClozeSegments(source: string, maxBlanks = 5): ClozeSegment[] {
  const text = source.trim()
  if (!text) return []
  const limit = Math.max(1, Math.min(6, maxBlanks))

  const tokens = tokenize(text)
  const flat: { text: string; blank: boolean }[] = []
  for (const token of tokens) {
    if (!token.formula && token.text.includes('==')) {
      const parts = token.text.split(/==([\s\S]*?)==/g)
      parts.forEach((part, index) => {
        if (!part) return
        flat.push({ text: part, blank: index % 2 === 1 })
      })
    } else {
      flat.push({ text: token.text, blank: false })
    }
  }

  const marked = flat.filter((item) => item.blank)
  let blanks: boolean[]
  if (marked.length > 0) {
    // 超出建议上限的标记保留可见，保证单卡 3~6 个关键空
    let seen = 0
    blanks = flat.map((item) => {
      if (!item.blank) return false
      seen += 1
      return seen <= limit
    })
  } else {
    // 按分句位置给非公式 token 编号，挑选长度适中的关键句
    const candidates: { index: number; length: number }[] = []
    flat.forEach((item, index) => {
      if (item.text.trim().startsWith('$') || item.text.trim().startsWith('\\')) return
      const clauses = item.text.split(CLAUSE_SPLIT).filter((part) => part.trim().length >= 2)
      if (clauses.length === 0) return
      // 用一个代表长度表示本 token 的候选权重
      candidates.push({ index, length: clauses.reduce((sum, c) => sum + c.trim().length, 0) })
    })
    const chosen = new Set<number>()
    const target = Math.min(limit, candidates.length)
    if (target > 0) {
      // 均匀取样，避免所有空都挤在开头
      for (let i = 0; i < target; i++) {
        const pos = Math.round(((i + 0.5) * candidates.length) / target - 0.5)
        chosen.add(candidates[Math.min(candidates.length - 1, Math.max(0, pos))].index)
      }
    }
    blanks = flat.map((_, index) => chosen.has(index))
  }

  const merged: ClozeSegment[] = []
  flat.forEach((item, index) => {
    const blank = blanks[index]
    const prev = merged[merged.length - 1]
    if (prev && prev.blank === blank) {
      prev.text += item.text
    } else {
      merged.push({ key: '', text: item.text, blank })
    }
  })
  return merged
    .filter((segment) => segment.text.trim().length > 0)
    .map((segment, index) => ({ ...segment, key: `c${index}` }))
}

/** 解析 A/B/C/D 选项，兼容分行与同行排版 */
export function parseOptions(text: string): ChoiceOption[] {
  const options: ChoiceOption[] = []
  for (const line of text.split(/\r?\n/)) {
    const match = line.match(OPTION_LINE)
    if (match) options.push({ letter: match[1], text: match[2].trim() })
  }
  if (options.length >= 2) return options

  // 同行排版：A. xxx  B. xxx  C. xxx  D. xxx
  const inline = text.split(/(?=[A-F][.、．:：])/g)
  for (const chunk of inline) {
    const match = chunk.trim().match(OPTION_LINE)
    if (match && !options.some((option) => option.letter === match[1])) {
      options.push({ letter: match[1], text: match[2].trim() })
    }
  }
  return options
}

/** 全半角归一 + 去空白与常见标点，供填空判分使用 */
export function normalizeAnswer(value: string): string {
  return value
    .replace(/[\uFF01-\uFF5E]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 0xfee0))
    .replace(/[\s$==\\，。；：、,.!！?？"'“”‘’()（）【】<>《》]/g, '')
    .replace(/\[|\]/g, '')
    .toLowerCase()
}

const CHOICE_TYPE = /选择|单选|多选|不定项/

/** 从参考答案中抽取用于核对的标准答案 */
export function extractAnswerKey(answer: string, questionType: string): string {
  const trimmed = answer.trim()
  if (!trimmed) return ''
  if (CHOICE_TYPE.test(questionType)) {
    const letter =
      trimmed.match(/(?:参考)?答案\s*[：:]\s*([A-F])/i)?.[1] ||
      trimmed.match(/正确答案\s*[：:]\s*([A-F])/i)?.[1] ||
      trimmed.match(/故选\s*([A-F])/i)?.[1] ||
      trimmed.match(/(?:^|\s)选\s*([A-F])/i)?.[1] ||
      (trimmed.length <= 12 ? trimmed.match(/\b([A-F])\b/i)?.[1] : undefined)
    if (letter) return letter.toUpperCase()
  }
  if (questionType.includes('判断')) {
    if (/^(正确|对|√|是|t|true)/i.test(trimmed)) return '正确'
    if (/^(错误|错|×|否|f|false)/i.test(trimmed)) return '错误'
  }
  const cleaned = trimmed.replace(ANSWER_LABEL, '')
  return cleaned.split(/\r?\n/)[0].trim()
}

/** 判分：支持选择题字母、判断题和 multiple 填空小问 */
export function checkAnswer(userAnswer: string, expectedAnswer: string): boolean {
  const cleanedExpected = expectedAnswer.replace(ANSWER_LABEL, '')
  const expected = normalizeAnswer(cleanedExpected)
  const user = normalizeAnswer(userAnswer)
  if (!expected || !user) return false
  if (expected === user) return true

  const expectedParts = cleanedExpected.split(/[；;]/).map(normalizeAnswer).filter(Boolean)
  if (expectedParts.length > 1) {
    const userParts = userAnswer
      .split(/[；;，,、\s]+/)
      .map(normalizeAnswer)
      .filter(Boolean)
    return (
      userParts.length === expectedParts.length &&
      userParts.every((part) =>
        expectedParts.some((target) => target === part || (part.length >= 2 && target.includes(part)))
      )
    )
  }
  // 简答/填空允许用户输入包含完整标准答案（如「解：x=2」），或标准答案包含用户填写的关键短语
  return (user.length >= 2 && expected.includes(user)) || (expected.length >= 2 && user.includes(expected))
}

/** 将解析/推导拆成折叠块步骤，配合「揭开下一个」逐步展开 */
export function splitSteps(text: string, maxSteps = 6): string[] {
  const trimmed = text.trim()
  if (!trimmed) return []
  const lines = trimmed
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
  if (lines.length <= 1) {
    const numbered = trimmed
      .split(/(?=(?:[（(]?\d{1,2}[）).、．]|[①②③④⑤⑥])\s*)/)
      .map((part) => part.trim())
      .filter(Boolean)
    if (numbered.length > 1) return numbered.slice(0, maxSteps)
    return [trimmed]
  }
  // 带编号的行各自成一步；相邻短行才合并，避免把每一行公式都算作一个折叠块
  const steps: string[] = []
  for (const line of lines) {
    const prev = steps[steps.length - 1]
    const numbered = /^(?:[（(]?\d{1,2}[）).、．]|[①②③④⑤⑥])/.test(line)
    if (!numbered && prev && prev.length < 24 && line.length < 24 && steps.length < maxSteps) {
      steps[steps.length - 1] = `${prev} ${line}`
    } else {
      steps.push(line)
    }
  }
  return steps.slice(0, maxSteps)
}

export function isDue(card: PracticeCardState, nowIso = new Date().toISOString()): boolean {
  return card.due_at <= nowIso
}

export function dueLabel(card: PracticeCardState | undefined, nowIso = new Date().toISOString()): string {
  if (!card) return '新题'
  if (card.due_at <= nowIso) return '待复习'
  const days = Math.ceil((Date.parse(card.due_at) - Date.parse(nowIso)) / 86_400_000)
  return days <= 1 ? '明天' : `${days} 天后`
}

/** 按队列与筛选条件挑出下一批待刷题 */
export function selectQueue(
  questions: { id: number; text: string; question_type: string; difficulty: number; knowledge: string[] }[],
  cards: Map<number, PracticeCardState>,
  queue: PracticeQueue,
  nowIso = new Date().toISOString()
): number[] {
  const out: number[] = []
  for (const q of questions) {
    const card = cards.get(q.id)
    if (queue === 'due' && (!card || card.due_at > nowIso)) continue
    if (queue === 'new' && card) continue
    if (queue === 'wrong' && card?.last_result !== 'again') continue
    out.push(q.id)
  }
  return out
}

/** 根据题型与是否含选项决定默认练习模式 */
export function defaultMode(questionType: string, options: ChoiceOption[], text: string): PracticeMode {
  if (options.length >= 2 && CHOICE_TYPE.test(questionType)) return 'choice'
  if (text.includes('==')) return 'cloze'
  return 'recall'
}

export function reviewHint(result: ReviewResult): string {
  if (result === 'again') return '立即重练'
  if (result === 'hard') return '1 天后再见'
  return '进入间隔复习'
}
