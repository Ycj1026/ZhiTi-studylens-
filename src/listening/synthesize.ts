/**
 * 合成编排：文本分块 → 文本哈希缓存 → 平台路由（主选失败按顺序降级）→ 字节拼接。
 *
 * 所有外部能力（HTTP 请求、缓存）都从参数注入，方便单测直接喂假数据。
 */

import { AudioCache, audioCache } from './cache'
import { base64ToBytes, concatBytes } from './codec'
import { PROVIDER_MAP, buildProviderRequest, extractProviderAudio } from './providers'
import { chunkRequestText, hashText } from './text'
import type {
  ListeningHttpPayload,
  ListeningHttpResponse,
  TtsCharAlignment,
  TtsExtraConfig,
  TtsProviderId,
  TtsSynthesisRequest
} from './types'

/** 主选失败时的默认降级顺序（同类能力优先：低延迟 → 多语言 → 高表现力）。 */
export const DEFAULT_FALLBACK_ORDER: TtsProviderId[] = ['google', 'azure', 'elevenlabs', 'cartesia', 'speechify']

export interface SynthesizeDeps {
  keys: Partial<Record<TtsProviderId, string>>
  extra: TtsExtraConfig
  request: (payload: ListeningHttpPayload) => Promise<ListeningHttpResponse>
  cache?: AudioCache
  fallbackOrder?: TtsProviderId[]
  onProgress?: (done: number, total: number, provider: TtsProviderId) => void
}

export interface SynthesizeOutcome {
  bytes: Uint8Array
  mime: string
  /** 实际出块的平台（降级后可能与请求里的 provider 不同） */
  provider: TtsProviderId
  chunkCount: number
  cacheHits: number
  /** 是否走了降级 */
  fallbackUsed: boolean
  alignment?: TtsCharAlignment
}

export function cacheKeyOf(req: TtsSynthesisRequest, chunk: string): string {
  const fingerprint = [
    'v1',
    req.provider,
    req.voiceId,
    req.model,
    req.speed.toFixed(2),
    req.pitch.toFixed(2),
    req.emotion,
    req.ssml ? 'ssml' : 'text',
    chunk
  ].join('|')
  return hashText(fingerprint)
}

function hasKey(provider: TtsProviderId, keys: SynthesizeDeps['keys']): boolean {
  const info = PROVIDER_MAP[provider]
  if (!info.requiresKey) return true
  return Boolean((keys[provider] ?? '').trim())
}

function statusText(status: number): string {
  return `HTTP ${status}`
}

export async function synthesize(req: TtsSynthesisRequest, deps: SynthesizeDeps): Promise<SynthesizeOutcome> {
  const info = PROVIDER_MAP[req.provider]
  if (!info) throw new Error(`未知的 TTS 平台：${req.provider}`)
  const chunks = chunkRequestText(req.text, info.maxChars, req.ssml)
  if (!chunks.length) throw new Error('请先输入要合成的文本')
  if (!req.voiceId.trim()) throw new Error('请填写或选择 voice_id')

  const order: TtsProviderId[] = []
  for (const candidate of [req.provider, ...(deps.fallbackOrder ?? DEFAULT_FALLBACK_ORDER)]) {
    if (!order.includes(candidate)) order.push(candidate)
  }
  const usable = order.filter((candidate) => hasKey(candidate, deps.keys))
  if (!usable.length) {
    throw new Error(`没有可用的 TTS 平台：请先在「密钥与平台」里填写 ${info.name} 的 ${info.keyLabel}`)
  }
  const primaryAvailable = usable[0] === req.provider
  if (!primaryAvailable) {
    throw new Error(`未填写 ${info.name} 的密钥（${info.keyLabel}），无法以该平台为主选`)
  }

  const cache = deps.cache ?? audioCache
  const parts: Uint8Array[] = []
  let mime = 'audio/mpeg'
  let usedProvider: TtsProviderId = req.provider
  let cacheHits = 0
  let fallbackUsed = false
  let alignment: TtsCharAlignment | undefined

  for (let index = 0; index < chunks.length; index++) {
    const chunk = chunks[index]
    const key = cacheKeyOf(req, chunk)
    const hit = await cache.get(key)
    if (hit) {
      parts.push(new Uint8Array(await hit.blob.arrayBuffer()))
      mime = hit.mime
      usedProvider = hit.provider
      cacheHits++
      deps.onProgress?.(index + 1, chunks.length, hit.provider)
      continue
    }

    const failures: string[] = []
    let landed: { bytes: Uint8Array; mime: string; provider: TtsProviderId; alignment?: TtsCharAlignment } | null = null
    for (const candidate of usable) {
      try {
        const payload = buildProviderRequest({ ...req, provider: candidate }, deps.keys[candidate] ?? '', deps.extra)
        const response = await deps.request(payload)
        if (response.status < 200 || response.status >= 300) {
          const detail = response.bodyBase64
            ? new TextDecoder('utf-8').decode(base64ToBytes(response.bodyBase64)).slice(0, 160)
            : ''
          throw new Error(`${statusText(response.status)} ${detail}`.trim())
        }
        const audio = extractProviderAudio(candidate, response.contentType, response.bodyBase64)
        landed = {
          bytes: base64ToBytes(audio.audioBase64),
          mime: audio.mime,
          provider: candidate,
          alignment: audio.alignment
        }
        break
      } catch (error) {
        failures.push(`${candidate}: ${(error as Error).message}`)
      }
    }
    if (!landed) {
      throw new Error(`合成失败（第 ${index + 1}/${chunks.length} 段）：${failures.join('；')}`)
    }
    if (landed.provider !== req.provider) fallbackUsed = true
    usedProvider = landed.provider
    mime = landed.mime
    parts.push(landed.bytes)
    if (chunks.length === 1 && landed.alignment) alignment = landed.alignment

    await cache.put({
      key,
      blob: new Blob([landed.bytes], { type: landed.mime }),
      mime: landed.mime,
      text: chunk,
      provider: landed.provider,
      voiceId: req.voiceId,
      createdAt: Date.now(),
      durationSec: 0,
      bytes: landed.bytes.length
    })
    deps.onProgress?.(index + 1, chunks.length, landed.provider)
  }

  return {
    bytes: parts.length === 1 ? parts[0] : concatBytes(parts),
    mime,
    provider: usedProvider,
    chunkCount: chunks.length,
    cacheHits,
    fallbackUsed,
    alignment
  }
}
