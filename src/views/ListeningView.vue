<script setup lang="ts">
/**
 * AI 听力工作台（教师端 · page:listening）
 * 文本 → 多平台 TTS 路由合成 → 播放 / 倍速 / A-B 循环 / 逐句高亮 / 缓存历史。
 * 权限：路由守卫 + Rust 命令（listening_http_request / listening_keys_*）双重校验。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  AlertTriangle,
  Download,
  KeyRound,
  Pause,
  Play,
  Repeat,
  RotateCcw,
  Save,
  SkipBack,
  SkipForward,
  Sparkles
} from 'lucide-vue-next'
import { toast } from '../composables/toast'
import { listeningHttpRequest, listeningKeysGet, listeningKeysSet } from '../listening/api'
import { audioCache } from '../listening/cache'
import { PROVIDERS, PROVIDER_MAP, DEFAULT_EXTRA } from '../listening/providers'
import { DEFAULT_FALLBACK_ORDER, synthesize } from '../listening/synthesize'
import { splitSentences } from '../listening/text'
import { activeSentenceIndex, buildSentenceTimings } from '../listening/timeline'
import type { ListeningHistoryItem, TtsCharAlignment, TtsExtraConfig, TtsProviderId } from '../listening/types'

const SAMPLE_TEXT =
  'Welcome to today’s business English listening practice. ' +
  'Our guest, Ms. Carter, explains how a small team plans its quarterly budget. ' +
  'Listen carefully for the three key figures, then repeat each sentence aloud. ' +
  '欢迎使用 AI 听力工作台，今天我们将练习商务英语听力。'

const EMOTIONS = [
  { value: 'neutral', label: '中性 neutral' },
  { value: 'calm', label: '平静 calm' },
  { value: 'cheerful', label: '明快 cheerful' },
  { value: 'story', label: '故事感 story' },
  { value: 'sad', label: '低沉 sad' },
  { value: 'angry', label: '激动 angry' }
]

const SPEED_PRESETS = [0.75, 1, 1.25, 1.5, 2]

const text = ref(SAMPLE_TEXT)
const provider = ref<TtsProviderId>('elevenlabs')
const voiceId = ref(PROVIDER_MAP.elevenlabs.voices[0].id)
const model = ref(PROVIDER_MAP.elevenlabs.models[0])
const speed = ref(1)
const pitch = ref(1)
const emotion = ref('neutral')
const ssml = ref(false)
const autoFallback = ref(true)

const providerInfo = computed(() => PROVIDER_MAP[provider.value])
const charCount = computed(() => text.value.trim().length)
const sentenceSlots = computed(() => splitSentences(text.value))
const sentenceCount = computed(() => sentenceSlots.value.length)

// ---- 密钥与附加配置 ----
const keysOpen = ref(false)
const keyDraft = ref<Record<string, string>>({})
const extra = ref<TtsExtraConfig>({ ...DEFAULT_EXTRA })
const savingKeys = ref(false)

// ---- 合成状态 ----
const generating = ref(false)
const progress = ref('')
const error = ref('')
const synthText = ref('')
const alignment = ref<TtsCharAlignment | undefined>(undefined)
const resultMeta = ref<{
  provider: TtsProviderId
  chunks: number
  cacheHits: number
  fallbackUsed: boolean
  bytes: number
} | null>(null)

// ---- 播放器 ----
const audioEl = ref<HTMLAudioElement | null>(null)
const audioUrl = ref('')
const duration = ref(0)
const currentTime = ref(0)
const playing = ref(false)
const rate = ref(1)
const loopA = ref<number | null>(null)
const loopB = ref<number | null>(null)
const loopEnabled = ref(false)

// ---- 历史 ----
const history = ref<ListeningHistoryItem[]>([])

const timings = computed(() => {
  if (!audioUrl.value || !synthText.value) return []
  return buildSentenceTimings(synthText.value, splitSentences(synthText.value), duration.value, alignment.value)
})

const activeIndex = computed(() => activeSentenceIndex(timings.value, currentTime.value))

const loopLabel = computed(() => {
  if (loopA.value === null && loopB.value === null) return '未设置循环'
  const fmt = (value: number | null) => (value === null ? '—' : `${value.toFixed(1)}s`)
  return `A ${fmt(loopA.value)} · B ${fmt(loopB.value)}`
})

function formatTime(value: number): string {
  if (!Number.isFinite(value) || value < 0) return '0:00'
  const total = Math.floor(value)
  const minutes = Math.floor(total / 60)
  const seconds = total % 60
  return `${minutes}:${seconds.toString().padStart(2, '0')}`
}

function selectProvider(id: TtsProviderId): void {
  provider.value = id
  const info = PROVIDER_MAP[id]
  if (!info.voices.some((item) => item.id === voiceId.value)) voiceId.value = info.voices[0]?.id ?? ''
  if (!info.models.includes(model.value)) model.value = info.models[0] ?? ''
}

function loadSample(): void {
  text.value = SAMPLE_TEXT
  ssml.value = false
}

function resetPlayer(): void {
  const el = audioEl.value
  if (el) el.pause()
  playing.value = false
  if (audioUrl.value) URL.revokeObjectURL(audioUrl.value)
  audioUrl.value = ''
  duration.value = 0
  currentTime.value = 0
  loopA.value = null
  loopB.value = null
  loopEnabled.value = false
  rate.value = 1
}

async function refreshHistory(): Promise<void> {
  try {
    history.value = await audioCache.list(12)
  } catch {
    history.value = []
  }
}

async function generate(): Promise<void> {
  if (generating.value) return
  if (!text.value.trim()) {
    toast('请先输入听力材料文本', 'warning')
    return
  }
  if (providerInfo.value.requiresKey && !(keyDraft.value[provider.value] ?? '').trim()) {
    error.value = `尚未填写 ${providerInfo.value.name} 的 ${providerInfo.value.keyLabel}，请在「密钥与平台」中配置。`
    keysOpen.value = true
    return
  }
  generating.value = true
  error.value = ''
  progress.value = '准备合成…'
  resetPlayer()
  const snapshot = text.value
  try {
    const outcome = await synthesize(
      {
        text: snapshot,
        provider: provider.value,
        voiceId: voiceId.value,
        model: model.value,
        speed: speed.value,
        pitch: pitch.value,
        emotion: emotion.value,
        ssml: ssml.value
      },
      {
        keys: keyDraft.value,
        extra: extra.value,
        request: listeningHttpRequest,
        fallbackOrder: autoFallback.value ? DEFAULT_FALLBACK_ORDER : [],
        onProgress: (done, total, used) => {
          progress.value = `合成中 ${done}/${total} · ${PROVIDER_MAP[used].name}`
        }
      }
    )
    synthText.value = snapshot
    alignment.value = outcome.alignment
    resultMeta.value = {
      provider: outcome.provider,
      chunks: outcome.chunkCount,
      cacheHits: outcome.cacheHits,
      fallbackUsed: outcome.fallbackUsed,
      bytes: outcome.bytes.length
    }
    const blob = new Blob([outcome.bytes], { type: outcome.mime })
    audioUrl.value = URL.createObjectURL(blob)
    progress.value = ''
    await refreshHistory()
    if (outcome.fallbackUsed) {
      toast(`主平台未成功，已自动降级到 ${PROVIDER_MAP[outcome.provider].name}`, 'warning', 3600)
    }
  } catch (err) {
    error.value = (err as Error).message || '合成失败'
    progress.value = ''
  } finally {
    generating.value = false
  }
}

// ---- 播放器事件 ----
function onLoadedMetadata(): void {
  const el = audioEl.value
  if (!el) return
  duration.value = Number.isFinite(el.duration) ? el.duration : 0
  el.playbackRate = rate.value
}

function onTimeUpdate(): void {
  const el = audioEl.value
  if (!el) return
  currentTime.value = el.currentTime
  if (loopEnabled.value && loopA.value !== null && loopB.value !== null && loopB.value > loopA.value) {
    if (el.currentTime >= loopB.value - 0.02 || el.currentTime < loopA.value - 0.25) {
      el.currentTime = loopA.value
    }
  }
}

function onEnded(): void {
  playing.value = false
}

async function togglePlay(): Promise<void> {
  const el = audioEl.value
  if (!el || !audioUrl.value) return
  if (playing.value) {
    el.pause()
    return
  }
  try {
    await el.play()
  } catch (err) {
    toast(`播放失败：${(err as Error).message}`, 'error')
  }
}

function onPlayState(): void {
  playing.value = true
}

function onPauseState(): void {
  playing.value = false
}

function seekTo(value: number): void {
  const el = audioEl.value
  if (!el || !Number.isFinite(value)) return
  el.currentTime = Math.max(0, Math.min(value, duration.value || value))
  currentTime.value = el.currentTime
}

function nudge(seconds: number): void {
  const el = audioEl.value
  if (!el) return
  seekTo(el.currentTime + seconds)
}

function setRate(value: number): void {
  rate.value = value
  const el = audioEl.value
  if (el) el.playbackRate = value
}

function markA(): void {
  loopA.value = currentTime.value
  if (loopB.value !== null && loopB.value <= loopA.value) loopB.value = null
}

function markB(): void {
  if (loopA.value === null) {
    toast('请先设置 A 点', 'warning')
    return
  }
  if (currentTime.value <= loopA.value) {
    toast('B 点需要在 A 点之后', 'warning')
    return
  }
  loopB.value = currentTime.value
  loopEnabled.value = true
}

function clearLoop(): void {
  loopA.value = null
  loopB.value = null
  loopEnabled.value = false
}

function jumpToSentence(index: number): void {
  const timing = timings.value[index]
  if (!timing) return
  seekTo(timing.start + 0.01)
  void audioEl.value?.play().catch(() => {})
}

function downloadAudio(): void {
  if (!audioUrl.value) return
  const anchor = document.createElement('a')
  anchor.href = audioUrl.value
  anchor.download = `studylens-listening-${Date.now()}.mp3`
  anchor.click()
}

async function saveKeys(): Promise<void> {
  savingKeys.value = true
  try {
    await listeningKeysSet(keyDraft.value)
    localStorage.setItem('listening.extra', JSON.stringify(extra.value))
    toast('听力工作台密钥已保存到系统凭据管理器', 'success')
    keysOpen.value = false
  } catch (err) {
    toast((err as Error).message || '保存密钥失败', 'error')
  } finally {
    savingKeys.value = false
  }
}

async function clearCache(): Promise<void> {
  await audioCache.clear()
  await refreshHistory()
  toast('本地音频缓存已清空', 'success')
}

onMounted(async () => {
  try {
    const rawExtra = localStorage.getItem('listening.extra')
    if (rawExtra) {
      const parsed = JSON.parse(rawExtra) as Partial<TtsExtraConfig>
      extra.value = { ...extra.value, ...parsed }
    }
  } catch {
    /* 配置损坏就用默认值 */
  }
  try {
    keyDraft.value = await listeningKeysGet()
  } catch {
    keyDraft.value = {}
  }
  await refreshHistory()
})

onBeforeUnmount(() => {
  resetPlayer()
})
</script>

<template>
  <div class="view">
    <div class="workspace listening-page">
      <!-- 左：文本与参数 -->
      <section class="card listening-editor">
        <div class="editor-head">
          <div>
            <div class="section-title">听力材料</div>
            <div class="hint">长文会按句子自动分块合成，转录文本、SSML 与参数都只在本机处理。</div>
          </div>
          <div class="editor-tools">
            <label class="ssml-toggle" title="把文本按 SSML 标记语言发送（仅 Google / Azure 支持）">
              <input v-model="ssml" type="checkbox" /> SSML
            </label>
            <button class="btn btn-sm" @click="loadSample"><RotateCcw :size="13" /> 示例</button>
            <button class="btn btn-sm btn-ghost" :disabled="!text" @click="text = ''">清空</button>
          </div>
        </div>

        <textarea
          v-model="text"
          class="textarea listening-text"
          placeholder="粘贴或输入听力原文，例如一段英文对话或课文…"
          spellcheck="false"
        />
        <div class="editor-foot">
          <span class="stat-chip">{{ charCount }} 字</span>
          <span class="stat-chip">{{ sentenceCount }} 句</span>
          <span class="hint">{{ providerInfo.name }} 单次上限 {{ providerInfo.maxChars }} 字</span>
        </div>

        <div class="section-title provider-title">TTS 平台路由</div>
        <div class="provider-grid">
          <button
            v-for="item in PROVIDERS"
            :key="item.id"
            class="provider-card"
            :class="{ active: provider === item.id }"
            :title="item.hint"
            @click="selectProvider(item.id)"
          >
            <div class="provider-name">
              {{ item.name }}
              <span v-if="!item.requiresKey" class="badge badge-teal">本地</span>
            </div>
            <div class="provider-strength">{{ item.strength }}</div>
            <div class="provider-scene">{{ item.scene }}</div>
          </button>
        </div>

        <div class="param-grid">
          <label class="field param-field">
            <span class="label">voice_id</span>
            <input v-model="voiceId" class="input" list="listening-voice-options" placeholder="平台声线 ID" />
            <datalist id="listening-voice-options">
              <option v-for="voice in providerInfo.voices" :key="voice.id" :value="voice.id">{{ voice.label }}</option>
            </datalist>
          </label>
          <label class="field param-field">
            <span class="label">模型</span>
            <select v-model="model" class="select">
              <option v-for="name in providerInfo.models" :key="name" :value="name">{{ name }}</option>
            </select>
          </label>
          <label class="field param-field">
            <span class="label">情感</span>
            <select v-model="emotion" class="select">
              <option v-for="item in EMOTIONS" :key="item.value" :value="item.value">{{ item.label }}</option>
            </select>
          </label>
          <label class="field param-field">
            <span class="label">语速 {{ speed.toFixed(2) }}×</span>
            <input v-model.number="speed" type="range" min="0.5" max="2" step="0.05" class="range" />
          </label>
          <label class="field param-field">
            <span class="label">音调 {{ pitch.toFixed(2) }}</span>
            <input v-model.number="pitch" type="range" min="0.5" max="1.5" step="0.05" class="range" />
          </label>
          <label class="field param-field check-field">
            <span class="label">容灾</span>
            <label class="checkbox"> <input v-model="autoFallback" type="checkbox" /> 主平台失败自动降级 </label>
          </label>
        </div>

        <div class="actions-row">
          <button class="btn btn-primary" :disabled="generating || !text.trim()" @click="generate">
            <Sparkles :size="14" /> {{ generating ? '合成中…' : '生成音频' }}
          </button>
          <button class="btn btn-sm" :class="{ 'btn-ghost': !keysOpen }" @click="keysOpen = !keysOpen">
            <KeyRound :size="14" /> 密钥与平台
          </button>
          <span v-if="progress" class="hint">{{ progress }}</span>
        </div>

        <div v-if="error" class="alert-card">
          <AlertTriangle :size="15" />
          <span>{{ error }}</span>
        </div>

        <!-- 密钥与平台配置 -->
        <div v-if="keysOpen" class="keys-panel">
          <div class="section-title">API 密钥（存系统凭据管理器，不进数据库）</div>
          <div class="keys-grid">
            <label v-for="item in PROVIDERS.filter((p) => p.requiresKey)" :key="item.id" class="field">
              <span class="label">{{ item.name }}</span>
              <input
                v-model="keyDraft[item.id]"
                class="input"
                type="password"
                autocomplete="off"
                :placeholder="item.keyLabel"
              />
            </label>
            <label class="field">
              <span class="label">Azure Region</span>
              <input v-model="extra.azureRegion" class="input" placeholder="eastasia" />
            </label>
            <label class="field">
              <span class="label">本地 GPT-SoVITS 地址</span>
              <input v-model="extra.localBaseUrl" class="input" placeholder="http://127.0.0.1:9880/tts" />
            </label>
          </div>
          <div class="keys-actions">
            <button class="btn btn-sm btn-primary" :disabled="savingKeys" @click="saveKeys">
              <Save :size="13" /> {{ savingKeys ? '保存中…' : '保存密钥' }}
            </button>
            <span class="hint">密钥只随「合成」请求发给 Rust 网关，不写入本地数据库。</span>
          </div>
        </div>
      </section>

      <!-- 右：播放器与逐句高亮 -->
      <section class="card listening-player">
        <div class="section-title">播放器</div>

        <audio
          ref="audioEl"
          :src="audioUrl"
          preload="auto"
          @loadedmetadata="onLoadedMetadata"
          @timeupdate="onTimeUpdate"
          @play="onPlayState"
          @pause="onPauseState"
          @ended="onEnded"
        />

        <div v-if="!audioUrl" class="empty player-empty">
          <div class="empty-title">{{ generating ? '正在生成音频…' : '还没有音频' }}</div>
          <div class="empty-desc">在左侧填写文本并点击「生成音频」。合成的音频会缓存到本地，重复文本秒出。</div>
        </div>

        <template v-else>
          <div class="player-meta">
            <span class="badge badge-blue">{{ PROVIDER_MAP[resultMeta?.provider ?? provider].name }}</span>
            <span v-if="resultMeta?.chunks && resultMeta.chunks > 1" class="badge badge-gray">
              {{ resultMeta.chunks }} 段拼接
            </span>
            <span v-if="resultMeta?.cacheHits" class="badge badge-teal">缓存命中 {{ resultMeta.cacheHits }}</span>
            <span v-if="resultMeta?.fallbackUsed" class="badge badge-amber">已降级</span>
            <span class="hint">{{ Math.round((resultMeta?.bytes ?? 0) / 1024) }} KB</span>
          </div>

          <div class="player-progress">
            <span class="time-text">{{ formatTime(currentTime) }}</span>
            <input
              type="range"
              class="range progress-range"
              min="0"
              :max="duration || 0"
              step="0.01"
              :value="currentTime"
              @input="seekTo(Number(($event.target as HTMLInputElement).value))"
            />
            <span class="time-text">{{ formatTime(duration) }}</span>
          </div>

          <div class="player-controls">
            <button class="btn btn-icon btn-ghost" title="后退 5 秒" @click="nudge(-5)">
              <SkipBack :size="16" />
            </button>
            <button class="btn btn-icon btn-primary" :title="playing ? '暂停' : '播放'" @click="togglePlay">
              <Pause v-if="playing" :size="18" />
              <Play v-else :size="18" />
            </button>
            <button class="btn btn-icon btn-ghost" title="前进 5 秒" @click="nudge(5)">
              <SkipForward :size="16" />
            </button>
            <button class="btn btn-sm" title="下载 mp3" @click="downloadAudio"><Download :size="14" /> 导出</button>
          </div>

          <div class="player-row">
            <span class="row-label">倍速</span>
            <div class="segmented">
              <button
                v-for="preset in SPEED_PRESETS"
                :key="preset"
                class="seg-btn"
                :class="{ active: rate === preset }"
                @click="setRate(preset)"
              >
                {{ preset }}×
              </button>
            </div>
          </div>

          <div class="player-row">
            <span class="row-label">A-B 循环</span>
            <div class="loop-controls">
              <button class="btn btn-sm" @click="markA">设 A 点</button>
              <button class="btn btn-sm" @click="markB">设 B 点</button>
              <button
                class="btn btn-sm"
                :class="{ 'btn-primary': loopEnabled }"
                :disabled="loopA === null || loopB === null"
                @click="loopEnabled = !loopEnabled"
              >
                <Repeat :size="13" /> {{ loopEnabled ? '循环中' : '开启循环' }}
              </button>
              <button class="btn btn-sm btn-ghost" @click="clearLoop">清除</button>
            </div>
          </div>
          <div class="hint loop-label">{{ loopLabel }}（不改变音调）</div>

          <div class="section-title sentence-title">逐句跟读</div>
          <div v-if="sentenceSlots.length" class="sentence-list">
            <button
              v-for="slot in sentenceSlots"
              :key="slot.index"
              class="sentence-item"
              :class="{ active: activeIndex === slot.index }"
              @click="jumpToSentence(slot.index)"
            >
              <span class="sentence-no">{{ slot.index + 1 }}</span>
              <span class="sentence-text">{{ slot.text }}</span>
              <span v-if="timings[slot.index]" class="sentence-time">{{ formatTime(timings[slot.index].start) }}</span>
            </button>
          </div>
          <div v-else class="hint">文本为空，无句子可高亮。</div>
          <div class="hint">高亮按时间轴驱动：ElevenLabs 使用真实字符时间戳，其余平台按字数均速估算。</div>
        </template>

        <div class="section-title history-title">最近合成</div>
        <div v-if="!history.length" class="hint">暂无缓存记录。</div>
        <div v-else class="history-list">
          <div v-for="item in history" :key="item.key" class="history-item">
            <span class="badge badge-gray">{{ PROVIDER_MAP[item.provider]?.name ?? item.provider }}</span>
            <span class="history-text">{{ item.text.slice(0, 48) }}{{ item.text.length > 48 ? '…' : '' }}</span>
            <span class="hint">{{ Math.round(item.bytes / 1024) }} KB</span>
          </div>
          <button class="btn btn-sm btn-ghost" @click="clearCache">清空缓存</button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.listening-page {
  display: grid;
  grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
  gap: 18px;
  align-items: start;
}
@media (max-width: 1180px) {
  .listening-page {
    grid-template-columns: minmax(0, 1fr);
  }
}
.listening-editor,
.listening-player {
  padding: 18px 20px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.editor-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
}
.editor-tools {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}
.ssml-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--zt-label-secondary);
  user-select: none;
}
.listening-text {
  min-height: 168px;
  resize: vertical;
  font-size: 14px;
  line-height: 1.8;
}
.editor-foot {
  display: flex;
  align-items: center;
  gap: 8px;
}
.provider-title {
  margin-top: 4px;
}
.provider-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
}
.provider-card {
  text-align: left;
  padding: 9px 10px;
  border-radius: 12px;
  border: 1px solid var(--zt-border-l3);
  background: var(--zt-bg-layer-1);
  color: var(--zt-label-primary);
  cursor: pointer;
  font: inherit;
  transition: border-color 0.15s ease;
}
.provider-card:hover {
  border-color: var(--zt-border-selected);
}
.provider-card.active {
  border-color: var(--zt-border-selected);
  background: var(--zt-interactive-bg-hover);
  box-shadow: inset 0 0 0 1px var(--zt-border-selected);
}
.provider-name {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
}
.provider-strength {
  margin-top: 3px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--zt-label-secondary);
}
.provider-scene {
  margin-top: 2px;
  font-size: 11px;
  line-height: 1.4;
  color: var(--zt-label-tertiary);
}
.param-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px 12px;
}
.param-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.check-field .checkbox {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--zt-label-secondary);
  min-height: 30px;
}
.range {
  width: 100%;
  accent-color: var(--zt-button-primary-fill, #2563eb);
}
.actions-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
}
.alert-card {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 9px 11px;
  border-radius: 10px;
  border: 1px solid var(--zt-state-error, #dc2626);
  background: var(--zt-state-error-tertiary, #fee2e2);
  color: var(--zt-label-primary);
  font-size: 12.5px;
  line-height: 1.6;
  word-break: break-word;
}
.keys-panel {
  border-top: 1px dashed var(--zt-border-l3);
  padding-top: 10px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.keys-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 12px;
}
.keys-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}
.player-empty {
  padding: 28px 8px;
}
.player-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.player-progress {
  display: flex;
  align-items: center;
  gap: 8px;
}
.progress-range {
  flex: 1;
}
.time-text {
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  color: var(--zt-label-tertiary);
  min-width: 38px;
}
.player-controls {
  display: flex;
  align-items: center;
  gap: 8px;
}
.btn-icon {
  width: 34px;
  height: 34px;
  justify-content: center;
  padding: 0;
}
.player-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.row-label {
  font-size: 12px;
  color: var(--zt-label-tertiary);
  width: 62px;
  flex-shrink: 0;
}
.loop-controls {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
}
.loop-label {
  margin-left: 70px;
}
.sentence-title,
.history-title {
  margin-top: 4px;
}
.sentence-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 300px;
  overflow-y: auto;
}
.sentence-item {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  width: 100%;
  text-align: left;
  padding: 6px 8px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--zt-label-primary);
  font: inherit;
  font-size: 13px;
  line-height: 1.6;
  cursor: pointer;
}
.sentence-item:hover {
  background: var(--zt-interactive-bg-hover);
}
.sentence-item.active {
  border-color: var(--zt-border-selected);
  background: var(--zt-interactive-bg-hover);
}
.sentence-no {
  flex-shrink: 0;
  width: 18px;
  font-size: 11px;
  color: var(--zt-label-tertiary);
  text-align: right;
}
.sentence-text {
  flex: 1;
  white-space: pre-wrap;
}
.sentence-time {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--zt-label-tertiary);
  font-variant-numeric: tabular-nums;
}
.history-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.history-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
.history-text {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--zt-label-secondary);
}
</style>
