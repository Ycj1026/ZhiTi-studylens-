/**
 * 逐句时间轴：
 * - 有字符级对齐（ElevenLabs with-timestamps）时按真实时间戳取句子起止；
 * - 没有时按句子字数均速估算（比例分配），足够支撑逐句高亮与点击跳转。
 */

import type { TtsCharAlignment, TtsSentenceSlot } from './types'

export interface SentenceTiming {
  start: number
  end: number
}

function weightOf(slot: TtsSentenceSlot): number {
  const text = slot.text
  let weight = 0
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i)
    // 字母/数字/汉字计 1，空白与标点计 0.3
    weight += code === 0x20 || code === 0x0a || code < 0x30 ? 0.3 : 1
  }
  return Math.max(1, weight)
}

export function buildSentenceTimings(
  text: string,
  slots: readonly TtsSentenceSlot[],
  durationSec: number,
  alignment?: TtsCharAlignment
): SentenceTiming[] {
  if (!slots.length) return []
  const total = durationSec > 0 ? durationSec : 0
  const direct = alignment && alignment.characters.length === text.length && alignment.startTimes.length === text.length
  if (direct && alignment) {
    return slots.map((slot) => {
      const start = alignment.startTimes[slot.startChar] ?? 0
      const lastIndex = Math.max(slot.startChar, Math.min(slot.endChar - 1, alignment.endTimes.length - 1))
      const end = alignment.endTimes[lastIndex] ?? start
      return { start, end: Math.max(end, start) }
    })
  }
  if (total <= 0) return slots.map(() => ({ start: 0, end: 0 }))
  const weights = slots.map(weightOf)
  const sum = weights.reduce((acc, item) => acc + item, 0)
  let cursor = 0
  return weights.map((weight) => {
    const start = cursor
    const end = cursor + (weight / sum) * total
    cursor = end
    return { start, end }
  })
}

/** 当前时间落在第几句；无时间轴时返回 -1。 */
export function activeSentenceIndex(timings: readonly SentenceTiming[], timeSec: number): number {
  if (!timings.length) return -1
  for (let i = 0; i < timings.length; i++) {
    if (timeSec >= timings[i].start && timeSec < timings[i].end) return i
  }
  return timeSec >= timings[timings.length - 1].end ? timings.length - 1 : 0
}
