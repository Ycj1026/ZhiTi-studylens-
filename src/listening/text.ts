/**
 * 听力工作台的纯文本工具：断句、长文分块、SSML 处理、内容哈希。
 * 全部是纯函数，方便单测（tests/unit/listening.spec.ts）。
 */

import type { TtsSentenceSlot } from './types'

const SENTENCE_ENDS = new Set(['。', '！', '？', '!', '?', '…', '；', ';', '\n'])
const CLOSERS = new Set(['”', '’', '"', "'", '）', ')', '】', '」', '』', '》'])

/**
 * 断句：中文标点 / 英文句末标点（后面必须跟空白或结尾，避免拆开小数与缩写）。
 * 返回的 startChar/endChar 对齐原文下标，供逐句高亮与时间轴映射使用。
 */
export function splitSentences(text: string): TtsSentenceSlot[] {
  const slots: TtsSentenceSlot[] = []
  let start = 0
  let i = 0
  const push = (from: number, to: number) => {
    // 去掉首尾空白，但保留下标指向原文
    let s = from
    let e = to
    while (s < e && /\s/.test(text[s])) s++
    while (e > s && /\s/.test(text[e - 1])) e--
    if (e <= s) return
    slots.push({ index: slots.length, text: text.slice(s, e), startChar: s, endChar: e })
  }
  while (i < text.length) {
    const ch = text[i]
    let boundary = false
    if (SENTENCE_ENDS.has(ch)) {
      boundary = true
    } else if (ch === '.') {
      const next = text[i + 1]
      // 小数点（后一位是数字）不算句末；「3.14」「2.71.」都能正确处理
      boundary = next === undefined || /\s/.test(next)
    }
    if (!boundary) {
      i++
      continue
    }
    let end = i + 1
    // 吃掉紧随的收尾引号/括号
    while (end < text.length && CLOSERS.has(text[end])) end++
    push(start, end)
    start = end
    i = end
  }
  if (start < text.length) push(start, text.length)
  return slots
}

function needsSpace(prev: string, next: string): boolean {
  if (!prev || !next) return false
  const last = prev[prev.length - 1]
  if (/\s/.test(last)) return false
  return last.charCodeAt(0) < 128 && next.charCodeAt(0) < 128
}

/** 把超长单句按空白/逗号切到 limit 以内；实在切不开就硬切。 */
export function cutLongSentence(sentence: string, limit: number): string[] {
  if (sentence.length <= limit) return [sentence]
  const pieces: string[] = []
  let rest = sentence
  while (rest.length > limit) {
    let cut = -1
    const window = rest.slice(0, limit)
    for (const mark of ['，', ',', ' ', '、', '；', ';']) {
      const idx = window.lastIndexOf(mark)
      if (idx > Math.floor(limit * 0.4)) {
        cut = idx + 1
        break
      }
    }
    if (cut <= 0) cut = limit
    pieces.push(rest.slice(0, cut).trim())
    rest = rest.slice(cut).trim()
  }
  if (rest) pieces.push(rest)
  return pieces.filter((item) => item.length > 0)
}

/** 按句聚合分块：尽量在句子边界切开，每块不超过 limit 字符。 */
export function chunkSentences(slots: readonly TtsSentenceSlot[], limit: number): string[] {
  const max = Math.max(1, limit)
  const chunks: string[] = []
  let current = ''
  const flush = () => {
    if (current.trim()) chunks.push(current.trim())
    current = ''
  }
  for (const slot of slots) {
    const pieces = cutLongSentence(slot.text, max)
    for (const piece of pieces) {
      if (!current) {
        current = piece
        continue
      }
      const candidate = needsSpace(current, piece) ? `${current} ${piece}` : `${current}${piece}`
      if (candidate.length > max) {
        flush()
        current = piece
      } else {
        current = candidate
      }
    }
  }
  flush()
  return chunks
}

/** 纯文本请求的分块入口。 */
export function chunkText(text: string, limit: number): string[] {
  const trimmed = text.trim()
  if (!trimmed) return []
  return chunkSentences(splitSentences(trimmed), limit)
}

/**
 * 请求分块：SSML 不做自动切分（切标签会破坏语音控制），超限时直接报错。
 */
export function chunkRequestText(text: string, limit: number, ssml: boolean): string[] {
  const trimmed = text.trim()
  if (!trimmed) return []
  if (ssml) {
    if (trimmed.length > limit) {
      throw new Error(`SSML 文本超过单次上限（${limit} 字），请缩短文本或关闭 SSML 后交给自动分块`)
    }
    return [trimmed]
  }
  return chunkText(trimmed, limit)
}

export function escapeXml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;')
}

const ENTITIES: Record<string, string> = {
  '&amp;': '&',
  '&lt;': '<',
  '&gt;': '>',
  '&quot;': '"',
  '&apos;': "'"
}

/** 把 SSML 剥成纯文本（给不支持 SSML 的平台用）。 */
export function ssmlToText(ssml: string): string {
  return ssml
    .replace(/<[^>]*>/g, '')
    .replace(/&(amp|lt|gt|quot|apos);/g, (all) => ENTITIES[all] ?? all)
    .replace(/[ \t]+/g, ' ')
    .trim()
}

/** 46 位 hex 的内容哈希（FNV-1a 双种子），用作缓存键。 */
export function hashText(input: string): string {
  let h1 = 0x811c9dc5
  let h2 = 0x9e3779b9
  for (let i = 0; i < input.length; i++) {
    const code = input.charCodeAt(i)
    h1 ^= code
    h1 = Math.imul(h1, 0x01000193) >>> 0
    h2 = Math.imul(h2 ^ code, 0x85ebca6b) >>> 0
  }
  return h1.toString(16).padStart(8, '0') + h2.toString(16).padStart(8, '0')
}
