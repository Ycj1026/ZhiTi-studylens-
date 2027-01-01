/**
 * TTS 平台适配层：`PROVIDERS` 描述平台能力，`buildProviderRequest` 把统一请求翻成
 * 各家 REST 报文，`extractProviderAudio` 把响应还原成音频字节 +（可选）字符对齐。
 *
 * 网络由 Rust 侧 `listening_http_request` 代发（绕开 WebView CORS，并做域名白名单），
 * 本文件只做「拼请求 / 拆响应」的纯函数，方便替换与单测。
 */

import { base64ToBytes, concatBytes, utf8FromBase64 } from './codec'
import { escapeXml, ssmlToText } from './text'
import type {
  ListeningHttpPayload,
  TtsCharAlignment,
  TtsExtraConfig,
  TtsProviderId,
  TtsProviderInfo,
  TtsSynthesisRequest
} from './types'

export const PROVIDERS: TtsProviderInfo[] = [
  {
    id: 'elevenlabs',
    name: 'ElevenLabs',
    strength: '极高表现力，多说话人对话与情感提示',
    scene: '沉浸式故事听力、多角色对话训练',
    requiresKey: true,
    keyLabel: 'ElevenLabs API Key（xi-api-key）',
    supportsSsml: false,
    supportsTimestamps: true,
    supportsStreaming: true,
    maxChars: 2400,
    models: ['eleven_multilingual_v2', 'eleven_turbo_v2_5', 'eleven_flash_v2_5'],
    voices: [
      { id: '21m00Tcm4TlvDq8ikWAM', label: 'Rachel（女声 · 旁白）' },
      { id: 'AZnzlk1XvdvUeBnXmlld', label: 'Domi（女声 · 稳健）' },
      { id: 'EXAVITQu4vr4xnSDxMaL', label: 'Bella（女声 · 叙事）' },
      { id: 'pNInz6obpgDQGcFmaJgB', label: 'Adam（男声 · 沉稳）' }
    ],
    hint: '支持 with-timestamps 返回字符级时间戳，精听逐句高亮最准。'
  },
  {
    id: 'google',
    name: 'Google Cloud TTS',
    strength: '80+ 语言/方言，Chirp 3 HD 等高质量模型',
    scene: '多语种泛听、全球口音适应训练',
    requiresKey: true,
    keyLabel: 'Google API Key（Web 服务密钥）',
    supportsSsml: true,
    supportsTimestamps: false,
    supportsStreaming: false,
    maxChars: 4500,
    models: ['default'],
    voices: [
      { id: 'en-US-Chirp3-HD-Charon', label: 'Chirp3 HD · Charon（男声）' },
      { id: 'en-US-Chirp3-HD-Kore', label: 'Chirp3 HD · Kore（女声）' },
      { id: 'en-US-Neural2-F', label: 'Neural2-F（女声）' },
      { id: 'zh-CN-Neural2-A', label: '中文 · Neural2-A（女声）' }
    ],
    hint: 'voiceId 按「语言-型号-声线」直接填写；语音自带语言代码，无需额外配置。'
  },
  {
    id: 'azure',
    name: 'Azure AI Speech',
    strength: 'SSML 能力最强，自定义词典与发音控制',
    scene: '专业术语听力、特定发音纠正训练',
    requiresKey: true,
    keyLabel: 'Azure Speech 密钥（Ocp-Apim-Subscription-Key）',
    supportsSsml: true,
    supportsTimestamps: false,
    supportsStreaming: false,
    maxChars: 3000,
    models: ['neural'],
    voices: [
      { id: 'en-US-AvaMultilingualNeural', label: 'Ava（多语言女声）' },
      { id: 'en-US-AndrewNeural', label: 'Andrew（男声）' },
      { id: 'en-US-GuyNeural', label: 'Guy（男声）' },
      { id: 'zh-CN-XiaoxiaoNeural', label: '晓晓（中文女声）' }
    ],
    hint: '需要在密钥面板里填 Region（如 eastasia）；SSML 会按 voice 自动包 <speak> 外壳。'
  },
  {
    id: 'cartesia',
    name: 'Cartesia',
    strength: '<100ms 极低延迟，为实时对话 Agent 设计',
    scene: '实时语音交互、AI 口语陪练',
    requiresKey: true,
    keyLabel: 'Cartesia API Key（X-API-Key）',
    supportsSsml: false,
    supportsTimestamps: false,
    supportsStreaming: true,
    maxChars: 2000,
    models: ['sonic-2', 'sonic-3'],
    voices: [
      { id: 'f786b574-daa5-4673-aa0c-cbe3e8534c02', label: 'Katie（女声）' },
      { id: 'a0e99841-438c-4a64-b679-ae501e7d6091', label: 'Barry（男声）' }
    ],
    hint: '默认按 mp3/44.1kHz 输出；极低延迟场景建议缩短文本块。'
  },
  {
    id: 'speechify',
    name: 'Speechify',
    strength: '带时间戳的流式音频，文本与音频精准同步',
    scene: '精听跟读、逐字/逐句高亮显示',
    requiresKey: true,
    keyLabel: 'Speechify API Key（Bearer）',
    supportsSsml: false,
    supportsTimestamps: true,
    supportsStreaming: true,
    maxChars: 2000,
    models: ['simba-english'],
    voices: [
      { id: 'matthew', label: 'Matthew（男声）' },
      { id: 'henry', label: 'Henry（男声）' },
      { id: 'emily', label: 'Emily（女声）' }
    ],
    hint: '音频以 base64 JSON 返回；逐句高亮在拿到 speech marks 前先用均速估算。'
  },
  {
    id: 'local',
    name: '本地 GPT-SoVITS',
    strength: '离线推理、声音克隆，数据不出本机',
    scene: '隐私敏感、无外网环境；自建服务',
    requiresKey: false,
    keyLabel: '（本地服务无需密钥）',
    supportsSsml: false,
    supportsTimestamps: false,
    supportsStreaming: false,
    maxChars: 1200,
    models: ['gpt-sovits'],
    voices: [{ id: 'default', label: '默认参考音色' }],
    hint: '在附加配置里填服务地址（如 http://127.0.0.1:9880/tts），按 GPT-SoVITS api_v2 报文请求。'
  }
]

export const PROVIDER_MAP: Record<TtsProviderId, TtsProviderInfo> = PROVIDERS.reduce(
  (acc, item) => {
    acc[item.id] = item
    return acc
  },
  {} as Record<TtsProviderId, TtsProviderInfo>
)

export const DEFAULT_EXTRA: TtsExtraConfig = { azureRegion: 'eastasia', localBaseUrl: 'http://127.0.0.1:9880/tts' }

const LANGUAGE_BY_VOICE_ID: Array<[RegExp, string]> = [
  [/^zh/i, 'zh-CN'],
  [/^ja/i, 'ja-JP'],
  [/^ko/i, 'ko-KR'],
  [/^en/i, 'en-US']
]

function languageOf(voiceId: string): string {
  for (const [pattern, lang] of LANGUAGE_BY_VOICE_ID) if (pattern.test(voiceId)) return lang
  return 'en-US'
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value))
}

function signedPercent(delta: number): string {
  const rounded = Math.round(delta * 100)
  return rounded >= 0 ? `+${rounded}%` : `${rounded}%`
}

const EMOTION_STYLE: Record<string, number> = {
  calm: 0.15,
  neutral: 0.3,
  cheerful: 0.6,
  story: 0.8,
  sad: 0.25,
  angry: 0.85
}

function azureSsml(req: TtsSynthesisRequest): string {
  if (req.ssml && /<speak[\s>]/i.test(req.text)) return req.text.trim()
  const text = req.ssml ? ssmlToText(req.text) : req.text
  const lang = languageOf(req.voiceId)
  const rate = signedPercent(req.speed - 1)
  const pitch = signedPercent(req.pitch - 1)
  return (
    `<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="${lang}">` +
    `<voice name="${escapeXml(req.voiceId)}">` +
    `<prosody rate="${rate}" pitch="${pitch}">${escapeXml(text)}</prosody>` +
    `</voice></speak>`
  )
}

/** 把统一请求翻成各平台 REST 报文（含鉴权头）。key 为空时由调用方先拦。 */
export function buildProviderRequest(
  req: TtsSynthesisRequest,
  apiKey: string,
  extra: TtsExtraConfig = DEFAULT_EXTRA
): ListeningHttpPayload {
  const key = apiKey.trim()
  const plain = req.ssml ? ssmlToText(req.text) : req.text
  switch (req.provider) {
    case 'elevenlabs': {
      const body = {
        text: plain,
        model_id: req.model || 'eleven_multilingual_v2',
        voice_settings: {
          stability: 0.5,
          similarity_boost: 0.75,
          style: EMOTION_STYLE[req.emotion] ?? EMOTION_STYLE.neutral,
          speed: clamp(req.speed, 0.7, 1.2)
        }
      }
      return {
        url: `https://api.elevenlabs.io/v1/text-to-speech/${encodeURIComponent(req.voiceId)}/with-timestamps?output_format=mp3_44100_128`,
        headers: { 'xi-api-key': key, 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      }
    }
    case 'google': {
      const body = {
        input: req.ssml ? { ssml: req.text.trim() } : { text: plain },
        voice: { languageCode: languageOf(req.voiceId), name: req.voiceId },
        audioConfig: {
          audioEncoding: 'MP3',
          speakingRate: clamp(req.speed, 0.25, 4),
          pitch: Math.round((req.pitch - 1) * 12)
        }
      }
      return {
        url: `https://texttospeech.googleapis.com/v1/text:synthesize?key=${encodeURIComponent(key)}`,
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      }
    }
    case 'azure': {
      const region = (extra.azureRegion || 'eastasia').trim()
      return {
        url: `https://${region}.tts.speech.microsoft.com/cognitiveservices/v1`,
        headers: {
          'Ocp-Apim-Subscription-Key': key,
          'Content-Type': 'application/ssml+xml',
          'X-Microsoft-OutputFormat': 'audio-24khz-48kbitrate-mono-mp3'
        },
        body: azureSsml(req)
      }
    }
    case 'cartesia': {
      const body = {
        model_id: req.model || 'sonic-2',
        transcript: plain,
        voice: { mode: 'id', id: req.voiceId },
        language: 'en',
        output_format: { container: 'mp3', bit_rate: 128000, sample_rate: 44100 },
        generation_config: {
          speed: clamp(req.speed, 0.6, 1.5),
          emotion: req.emotion && req.emotion !== 'neutral' ? [req.emotion] : undefined
        }
      }
      return {
        url: 'https://api.cartesia.ai/tts/bytes',
        headers: {
          'X-API-Key': key,
          'Cartesia-Version': '2024-06-10',
          'Content-Type': 'application/json'
        },
        body: JSON.stringify(body)
      }
    }
    case 'speechify': {
      const body = {
        audio_format: { format: 'mp3' },
        voice_id: req.voiceId,
        input: plain,
        model: req.model || 'simba-english'
      }
      return {
        url: 'https://api.sws.speechify.com/v1/audio/speech',
        headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      }
    }
    case 'local': {
      const base = (extra.localBaseUrl || DEFAULT_EXTRA.localBaseUrl).replace(/\/+$/, '')
      const body = {
        text: plain,
        text_lang: 'auto',
        media_type: 'mp3',
        speed_factor: clamp(req.speed, 0.5, 2)
      }
      return {
        url: base,
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      }
    }
  }
}

export interface ExtractedAudio {
  /** 音频的 base64（不含 data: 前缀） */
  audioBase64: string
  mime: string
  alignment?: TtsCharAlignment
}

/** 从平台响应里拆出音频字节与（可选）字符级时间戳。 */
export function extractProviderAudio(provider: TtsProviderId, contentType: string, bodyBase64: string): ExtractedAudio {
  const trimmedType = (contentType || '').toLowerCase()
  if (trimmedType.includes('json') || trimmedType.includes('text/plain')) {
    let parsed: Record<string, unknown>
    try {
      parsed = JSON.parse(utf8FromBase64(bodyBase64)) as Record<string, unknown>
    } catch {
      throw new Error('平台返回的不是合法 JSON')
    }
    if (provider === 'elevenlabs') {
      const audio = typeof parsed.audio_base64 === 'string' ? parsed.audio_base64 : ''
      if (!audio) throw new Error('ElevenLabs 响应缺少 audio_base64')
      const alignment = parsed.alignment as Record<string, unknown> | undefined
      const characters = Array.isArray(alignment?.characters) ? (alignment.characters as string[]) : undefined
      const starts = Array.isArray(alignment?.character_start_times_seconds)
        ? (alignment.character_start_times_seconds as number[])
        : undefined
      const ends = Array.isArray(alignment?.character_end_times_seconds)
        ? (alignment.character_end_times_seconds as number[])
        : undefined
      return {
        audioBase64: audio,
        mime: 'audio/mpeg',
        alignment:
          characters && starts && ends && characters.length === starts.length && characters.length === ends.length
            ? { characters, startTimes: starts, endTimes: ends }
            : undefined
      }
    }
    const google = typeof parsed.audioContent === 'string' ? parsed.audioContent : ''
    if (provider === 'google') {
      if (!google) throw new Error('Google TTS 响应缺少 audioContent')
      return { audioBase64: google, mime: 'audio/mpeg' }
    }
    if (provider === 'speechify') {
      const audio = typeof parsed.audio_data === 'string' ? parsed.audio_data : ''
      if (!audio) throw new Error('Speechify 响应缺少 audio_data')
      return { audioBase64: audio, mime: 'audio/mpeg' }
    }
    throw new Error(`无法从 ${provider} 的 JSON 响应里找到音频字段`)
  }
  if (!bodyBase64) throw new Error('平台返回了空音频')
  const mime = trimmedType.startsWith('audio/') ? trimmedType.split(';')[0].trim() : 'audio/mpeg'
  return { audioBase64: bodyBase64, mime }
}

/** 字节级合并多段 mp3 音频（同一平台的输出参数一致时可直接拼接）。 */
export function concatAudioChunks(base64Chunks: readonly string[]): Uint8Array {
  return concatBytes(base64Chunks.map((chunk) => base64ToBytes(chunk)))
}
