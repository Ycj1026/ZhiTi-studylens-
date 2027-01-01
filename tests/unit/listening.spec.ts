import { describe, expect, it } from 'vitest'
import { AudioCache } from '../../src/listening/cache'
import { base64ToBytes } from '../../src/listening/codec'
import { buildProviderRequest, extractProviderAudio, PROVIDER_MAP } from '../../src/listening/providers'
import { DEFAULT_FALLBACK_ORDER, cacheKeyOf, synthesize, type SynthesizeDeps } from '../../src/listening/synthesize'
import { chunkRequestText, chunkText, escapeXml, hashText, splitSentences, ssmlToText } from '../../src/listening/text'
import { activeSentenceIndex, buildSentenceTimings } from '../../src/listening/timeline'
import type {
  ListeningHttpPayload,
  ListeningHttpResponse,
  TtsCharAlignment,
  TtsSynthesisRequest
} from '../../src/listening/types'

const b64 = (text: string) => btoa(text)

function jsonResponse(value: unknown): ListeningHttpResponse {
  return { status: 200, contentType: 'application/json', bodyBase64: b64(JSON.stringify(value)) }
}

describe('文本断句与分块', () => {
  it('中英文句末都能断句，并保留原文下标', () => {
    const text = 'Hello world. Second sentence! 第三句。第四句？'
    const slots = splitSentences(text)
    expect(slots.map((s) => s.text)).toEqual(['Hello world.', 'Second sentence!', '第三句。', '第四句？'])
    for (const slot of slots) expect(text.slice(slot.startChar, slot.endChar)).toBe(slot.text)
  })

  it('小数和缩写里的点不会误断', () => {
    const slots = splitSentences('Pi is 3.14 and e is 2.71. Done.')
    expect(slots.map((s) => s.text)).toEqual(['Pi is 3.14 and e is 2.71.', 'Done.'])
  })

  it('长文按句子合并到上限以内，且不丢内容', () => {
    const text = Array.from({ length: 20 }, (_, i) => `Sentence number ${i + 1}.`).join(' ')
    const chunks = chunkText(text, 60)
    expect(chunks.length).toBeGreaterThan(1)
    for (const chunk of chunks) expect(chunk.length).toBeLessThanOrEqual(60)
    expect(chunks.join(' ').replace(/\s+/g, ' ')).toBe(text.replace(/\s+/g, ' '))
  })

  it('单句超长时按逗号或空白硬切', () => {
    const long = 'alpha, beta, gamma, delta, epsilon, zeta, eta, theta'
    const chunks = chunkText(long, 20)
    expect(chunks.length).toBeGreaterThan(1)
    for (const chunk of chunks) expect(chunk.length).toBeLessThanOrEqual(20)
  })

  it('SSML 模式不自动切块，超限直接报错', () => {
    const ssml = '<speak>你好</speak>'
    expect(chunkRequestText(ssml, 100, true)).toEqual([ssml])
    expect(() => chunkRequestText(ssml, 5, true)).toThrow(/SSML/)
  })
})

describe('SSML 与哈希', () => {
  it('剥离标签并还原实体', () => {
    expect(ssmlToText('<speak>Tom &amp; Jerry<break time="1s"/>!</speak>')).toBe('Tom & Jerry!')
  })

  it('转义 XML 关键字符', () => {
    expect(escapeXml(`a<b>&"'`)).toBe('a&lt;b&gt;&amp;&quot;&apos;')
  })

  it('内容哈希稳定且对文本敏感', () => {
    expect(hashText('abc')).toBe(hashText('abc'))
    expect(hashText('abc')).not.toBe(hashText('abd'))
    expect(hashText('abc')).toHaveLength(16)
  })
})

describe('TTS 平台适配', () => {
  it('六个平台都有能力描述，单次上限为正数', () => {
    expect(Object.keys(PROVIDER_MAP)).toEqual(['elevenlabs', 'google', 'azure', 'cartesia', 'speechify', 'local'])
    for (const info of Object.values(PROVIDER_MAP)) {
      expect(info.maxChars).toBeGreaterThan(0)
      expect(info.models.length).toBeGreaterThan(0)
    }
  })

  it('ElevenLabs：with-timestamps 端点 + xi-api-key + 语速限幅', () => {
    const req = buildProviderRequest(
      {
        text: 'hi',
        provider: 'elevenlabs',
        voiceId: 'v1',
        model: 'eleven_multilingual_v2',
        speed: 2,
        pitch: 1,
        emotion: 'calm',
        ssml: false
      },
      'key-xi',
      { azureRegion: 'eastasia', localBaseUrl: '' }
    )
    expect(req.url).toContain('/v1/text-to-speech/v1/with-timestamps')
    expect(req.headers['xi-api-key']).toBe('key-xi')
    const body = JSON.parse(req.body)
    expect(body.text).toBe('hi')
    expect(body.voice_settings.speed).toBeLessThanOrEqual(1.2)
    expect(body.voice_settings.style).toBeGreaterThan(0)
  })

  it('Google：SSML 走 input.ssml，纯文本走 input.text', () => {
    const ssmlReq = buildProviderRequest(
      {
        text: '<speak>你好</speak>',
        provider: 'google',
        voiceId: 'zh-CN-Neural2-A',
        model: 'default',
        speed: 1,
        pitch: 1,
        emotion: 'neutral',
        ssml: true
      },
      'key-g',
      { azureRegion: 'eastasia', localBaseUrl: '' }
    )
    expect(ssmlReq.url).toContain('texttospeech.googleapis.com/v1/text:synthesize?key=key-g')
    expect(JSON.parse(ssmlReq.body).input).toEqual({ ssml: '<speak>你好</speak>' })
    expect(JSON.parse(ssmlReq.body).voice.languageCode).toBe('zh-CN')
  })

  it('Azure：自动包 <speak> 外壳并换算 rate/pitch 百分比', () => {
    const req = buildProviderRequest(
      {
        text: 'hello',
        provider: 'azure',
        voiceId: 'en-US-AvaMultilingualNeural',
        model: 'neural',
        speed: 1.2,
        pitch: 0.9,
        emotion: 'neutral',
        ssml: false
      },
      'key-az',
      { azureRegion: 'eastasia', localBaseUrl: '' }
    )
    expect(req.url).toBe('https://eastasia.tts.speech.microsoft.com/cognitiveservices/v1')
    expect(req.headers['Ocp-Apim-Subscription-Key']).toBe('key-az')
    expect(req.body).toContain('<speak')
    expect(req.body).toContain('rate="+20%"')
    expect(req.body).toContain('pitch="-10%"')
  })

  it('Cartesia / Speechify / 本地 GPT-SoVITS 的鉴权头与地址', () => {
    const base = { model: 'sonic-2', speed: 1, pitch: 1, emotion: 'neutral', ssml: false }
    const cartesia = buildProviderRequest({ ...base, text: 'hi', provider: 'cartesia', voiceId: 'vid' }, 'key-c', {
      azureRegion: '',
      localBaseUrl: ''
    })
    expect(cartesia.headers['X-API-Key']).toBe('key-c')
    expect(cartesia.url).toBe('https://api.cartesia.ai/tts/bytes')

    const speechify = buildProviderRequest(
      { ...base, text: 'hi', provider: 'speechify', voiceId: 'matthew', model: 'simba-english' },
      'key-s',
      { azureRegion: '', localBaseUrl: '' }
    )
    expect(speechify.headers.Authorization).toBe('Bearer key-s')
    expect(speechify.url).toBe('https://api.sws.speechify.com/v1/audio/speech')

    const local = buildProviderRequest(
      { ...base, text: 'hi', provider: 'local', voiceId: 'default', model: 'gpt-sovits' },
      '',
      { azureRegion: '', localBaseUrl: 'http://127.0.0.1:9880/tts/' }
    )
    expect(local.url).toBe('http://127.0.0.1:9880/tts')
    expect(JSON.parse(local.body).speed_factor).toBe(1)
  })

  it('解析各家响应：base64 音频 + ElevenLabs 字符对齐', () => {
    const el = extractProviderAudio(
      'elevenlabs',
      'application/json',
      b64(
        JSON.stringify({
          audio_base64: b64('AUDIO'),
          alignment: { characters: ['a'], character_start_times_seconds: [0], character_end_times_seconds: [0.1] }
        })
      )
    )
    expect(new TextDecoder().decode(base64ToBytes(el.audioBase64))).toBe('AUDIO')
    expect(el.alignment?.characters).toEqual(['a'])

    expect(
      extractProviderAudio('google', 'application/json', b64(JSON.stringify({ audioContent: b64('G') }))).audioBase64
    ).toBe(b64('G'))
    expect(
      extractProviderAudio('speechify', 'application/json', b64(JSON.stringify({ audio_data: b64('S') }))).audioBase64
    ).toBe(b64('S'))
    expect(extractProviderAudio('azure', 'audio/mpeg', b64('RAW')).audioBase64).toBe(b64('RAW'))
  })

  it('响应缺字段时抛出可读错误', () => {
    expect(() => extractProviderAudio('elevenlabs', 'application/json', b64('{}'))).toThrow(/audio_base64/)
    expect(() => extractProviderAudio('google', 'application/json', b64('not json'))).toThrow(/JSON/)
  })
})

describe('逐句时间轴', () => {
  const text = 'Short one. This is a much longer second sentence.'

  it('无时间戳时按字数比例分配总时长', () => {
    const slots = splitSentences(text)
    const timings = buildSentenceTimings(text, slots, 10)
    expect(timings).toHaveLength(2)
    expect(timings[0].start).toBe(0)
    expect(timings[1].start).toBeGreaterThan(0)
    expect(timings[1].end).toBeCloseTo(10, 5)
    expect(timings[1].end - timings[1].start).toBeGreaterThan(timings[0].end)
  })

  it('有字符级对齐时直接取真实时间戳', () => {
    const slots = splitSentences(text)
    const characters = text.split('')
    const startTimes = characters.map((_, i) => i * 0.1)
    const endTimes = characters.map((_, i) => (i + 1) * 0.1)
    const alignment: TtsCharAlignment = { characters, startTimes, endTimes }
    const timings = buildSentenceTimings(text, slots, 99, alignment)
    expect(timings[0].start).toBeCloseTo(startTimes[slots[0].startChar], 5)
    expect(timings[1].start).toBeCloseTo(startTimes[slots[1].startChar], 5)
  })

  it('按时间查询当前句', () => {
    const timings = [
      { start: 0, end: 0.5 },
      { start: 0.5, end: 1 }
    ]
    expect(activeSentenceIndex(timings, 0.1)).toBe(0)
    expect(activeSentenceIndex(timings, 0.7)).toBe(1)
    expect(activeSentenceIndex([], 1)).toBe(-1)
  })
})

describe('合成编排与缓存', () => {
  const makeReq = (overrides: Partial<TtsSynthesisRequest> = {}): TtsSynthesisRequest => ({
    text: 'Hello world.',
    provider: 'elevenlabs',
    voiceId: 'v1',
    model: 'eleven_multilingual_v2',
    speed: 1,
    pitch: 1,
    emotion: 'neutral',
    ssml: false,
    ...overrides
  })

  it('主平台失败自动降级，并在再次请求时命中缓存', async () => {
    const calls: string[] = []
    const request = async (payload: ListeningHttpPayload): Promise<ListeningHttpResponse> => {
      calls.push(payload.url)
      if (payload.url.includes('elevenlabs')) throw new Error('network down')
      return jsonResponse({ audioContent: b64('GOOGLE') })
    }
    const cache = new AudioCache(4)
    const options: SynthesizeDeps = {
      keys: { elevenlabs: 'k1', google: 'k2' },
      extra: { azureRegion: 'eastasia', localBaseUrl: '' },
      request,
      cache,
      fallbackOrder: ['google']
    }
    const first = await synthesize(makeReq(), options)
    expect(first.provider).toBe('google')
    expect(first.fallbackUsed).toBe(true)
    expect(calls.filter((url) => url.includes('elevenlabs'))).toHaveLength(1)

    const second = await synthesize(makeReq(), options)
    expect(second.cacheHits).toBe(1)
    expect(calls).toHaveLength(2)
  })

  it('长文本按平台上限分块并拼接字节', async () => {
    const text = Array.from({ length: 80 }, (_, i) => `Sentence number ${i}.`).join(' ')
    const request = async (): Promise<ListeningHttpResponse> => ({
      status: 200,
      contentType: 'audio/mpeg',
      bodyBase64: b64('MP3')
    })
    const cache = new AudioCache(4)
    const outcome = await synthesize(makeReq({ text, provider: 'local', voiceId: 'default', model: 'gpt-sovits' }), {
      keys: {},
      extra: { azureRegion: '', localBaseUrl: 'http://127.0.0.1:9880/tts' },
      request,
      cache,
      fallbackOrder: []
    })
    expect(outcome.chunkCount).toBeGreaterThan(1)
    expect(new TextDecoder().decode(outcome.bytes)).toBe('MP3'.repeat(outcome.chunkCount))
  })

  it('主选平台未填密钥时给出可操作报错', async () => {
    await expect(
      synthesize(makeReq(), {
        keys: {},
        extra: { azureRegion: '', localBaseUrl: '' },
        request: async () => ({ status: 200, contentType: 'audio/mpeg', bodyBase64: '' }),
        cache: new AudioCache(4),
        fallbackOrder: DEFAULT_FALLBACK_ORDER
      })
    ).rejects.toThrow(/密钥/)
  })

  it('缓存键区分平台与参数', () => {
    const a = cacheKeyOf(makeReq(), 'Hello world.')
    expect(a).toBe(cacheKeyOf(makeReq(), 'Hello world.'))
    expect(a).not.toBe(cacheKeyOf(makeReq({ provider: 'google' }), 'Hello world.'))
    expect(a).not.toBe(cacheKeyOf(makeReq({ speed: 1.5 }), 'Hello world.'))
  })

  it('AudioCache 支持写入、读取与按时间倒序列出', async () => {
    const cache = new AudioCache(4)
    const record = (key: string, createdAt: number) => ({
      key,
      blob: new Blob(['x'], { type: 'audio/mpeg' }),
      mime: 'audio/mpeg',
      text: `text-${key}`,
      provider: 'google' as const,
      voiceId: 'v',
      createdAt,
      durationSec: 1,
      bytes: 1
    })
    await cache.put(record('a', 1))
    await cache.put(record('b', 2))
    expect((await cache.get('a'))?.text).toBe('text-a')
    expect((await cache.list(10)).map((item) => item.key)).toEqual(['b', 'a'])
  })
})
