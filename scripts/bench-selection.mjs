// Node 22.6+，运行 node --experimental-strip-types scripts/bench-selection.mjs
import assert from 'node:assert/strict'
import { reactive, shallowReactive } from 'vue'
import { indexQuestions, orderedQuestions } from '../src/utils/questionList.ts'

const rows = Array.from({ length: 5000 }, (_, i) => ({ id: i + 1, text: '练习题 ' + i, knowledge: ['方程'] }))
const before = reactive(rows)
const after = shallowReactive(rows)
function median(run, ids) {
  const times = []
  for (let i = 0; i < 6; i++) {
    const start = performance.now()
    const result = run()
    const elapsed = performance.now() - start
    assert.deepEqual(
      result.map((q) => q.id),
      Array.from(ids)
    )
    if (i) times.push(elapsed)
  }
  return times.sort((a, b) => a - b)[2]
}
for (const count of [50, 500, 5000]) {
  const ids = reactive(
    Array.from({ length: count }, (_, i) => Math.floor(((count - i - 0.5) * rows.length) / count) + 1)
  )
  const previous = median(() => ids.map((id) => before.find((q) => q.id === id)).filter(Boolean), ids)
  const current = median(() => orderedQuestions(ids, indexQuestions(after)), ids)
  console.log(
    `5000 题中反序选 ${count} 道 → 按序取回摘要（含建索引，5 次中位数，不含渲染及文件 IO） ${previous.toFixed(2)} ms → ${current.toFixed(2)} ms, ${(previous / current).toFixed(1)}x`
  )
}
