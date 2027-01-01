/**
 * AI 听力工作台的数据词汇（教师端，`page:listening`）。
 *
 * 设计口径：
 * - `TtsProviderId` 只描述「平台」，具体端点/鉴权/报文由 providers.ts 适配；
 * - 统一请求 `TtsSynthesisRequest` 屏蔽平台差异（语速/音调/情感 → 各平台字段的映射见 providers.ts）；
 * - 合成结果只回二进制与（可选）字符级对齐，句子时间轴由 timeline.ts 统一推导。
 */

export type TtsProviderId = 'elevenlabs' | 'google' | 'azure' | 'cartesia' | 'speechify' | 'local'

export interface TtsVoicePreset {
  id: string
  label: string
}

/** 平台能力与场景说明（前端展示 + 路由校验用）。 */
export interface TtsProviderInfo {
  id: TtsProviderId
  name: string
  /** 一句话核心优势 */
  strength: string
  /** 适用听力场景 */
  scene: string
  /** 是否需要 API Key（本地 GPT-SoVITS 不需要） */
  requiresKey: boolean
  keyLabel: string
  /** 是否原生支持 SSML（false 时前端会把 SSML 剥成纯文本） */
  supportsSsml: boolean
  /** 是否返回字符级时间戳（ElevenLabs with-timestamps） */
  supportsTimestamps: boolean
  supportsStreaming: boolean
  /** 单次请求的安全字数上限（超出自动分块） */
  maxChars: number
  models: string[]
  voices: TtsVoicePreset[]
  hint: string
}

/** 平台级附加配置（不进请求体，只在适配器里用）。 */
export interface TtsExtraConfig {
  azureRegion: string
  localBaseUrl: string
}

/** 统一 TTS 请求（对应设计文档 POST /api/v1/tts/synthesize 的客户端形态）。 */
export interface TtsSynthesisRequest {
  text: string
  provider: TtsProviderId
  voiceId: string
  model: string
  /** 0.5 ~ 2.0，1.0 为原速 */
  speed: number
  /** 0.5 ~ 1.5，1.0 为原调 */
  pitch: number
  /** 情感提示，例如 neutral / calm / cheerful / story */
  emotion: string
  /** 文本是否按 SSML 处理（仅支持 SSML 的平台生效，其余平台自动剥标签） */
  ssml: boolean
}

export interface TtsSentenceSlot {
  index: number
  text: string
  /** 在原文字符串中的起止下标（slice 语义） */
  startChar: number
  endChar: number
}

/** 字符级时间戳（ElevenLabs alignment）。 */
export interface TtsCharAlignment {
  characters: string[]
  startTimes: number[]
  endTimes: number[]
}

export interface ListeningHttpPayload {
  url: string
  headers: Record<string, string>
  body: string
}

export interface ListeningHttpResponse {
  status: number
  bodyBase64: string
  contentType: string
}

/** 历史记录里的一条（缓存索引 + 元信息）。 */
export interface ListeningHistoryItem {
  key: string
  text: string
  provider: TtsProviderId
  voiceId: string
  createdAt: number
  durationSec: number
  bytes: number
}
