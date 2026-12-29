<script lang="ts">
import { repository } from '../services/repository'
import { peekQuestion } from '../store'
import { compressImage } from '../utils/image'

// 模块级缓存供选题、预检和换页共享。同一个媒体引用只解码一次。
const cache = new Map<string, string>()
const pending = new Map<string, Promise<string>>()

async function thumbnail(id: number, key: string) {
  const hit = cache.get(key)
  if (hit) {
    cache.delete(key)
    cache.set(key, hit)
    return hit
  }
  const loading = pending.get(key)
  if (loading) return loading
  const task = (async () => {
    const detail = peekQuestion(id)
    const url = (detail?.image_key === key && detail.image) || (await repository.mediaDataUrl(key))
    const small = await compressImage(url, 320, 0.8).catch(() => '')
    if (small) {
      cache.set(key, small)
      if (cache.size > 240) cache.delete(cache.keys().next().value!)
    }
    return small || url
  })().finally(() => pending.delete(key))
  pending.set(key, task)
  return task
}
</script>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { QuestionSummary } from '../types'

const props = withDefaults(defineProps<{ question: Pick<QuestionSummary, 'id' | 'image_key'>; alt?: string }>(), {
  alt: '题目图片'
})
const src = ref('')
const placeholder = ref<HTMLElement>()
const visible = ref(false)
let observer: IntersectionObserver | undefined

onMounted(() => {
  if (typeof IntersectionObserver === 'undefined' || !placeholder.value) {
    visible.value = true
    return
  }
  observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return
      observer?.disconnect()
      visible.value = true
    },
    { rootMargin: '160px' }
  )
  observer.observe(placeholder.value)
})
onBeforeUnmount(() => observer?.disconnect())
watch([visible, () => props.question.id, () => props.question.image_key], async ([ready, id, key], _, cleanup) => {
  let cancelled = false
  cleanup(() => {
    cancelled = true
  })
  src.value = ''
  if (!ready) return
  const result = key ? await thumbnail(id, key).catch(() => '') : peekQuestion(id)?.image
  if (!cancelled) src.value = result || ''
})
</script>

<template>
  <img v-if="src" class="question-thumb" :src="src" :alt="alt" loading="lazy" draggable="false" />
  <div v-else ref="placeholder" class="question-thumb question-thumb--empty" />
</template>

<style scoped>
.question-thumb {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: contain;
  object-position: center;
  background: #f8fafc;
}
.question-thumb--empty {
  background: linear-gradient(135deg, #f8fafc 0%, #eef2f7 100%);
}
</style>
