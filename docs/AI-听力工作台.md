# AI 听力工作台（教师端）

> 桌面端（Windows / Tauri 2 + Vue 3）内置的「文本 → 听力音频」工作台，权限码 `page:listening`，
> 仅教师工作台可见。功能代码：`src/listening/`、`src/views/ListeningView.vue`、`src-tauri/src/listening.rs`。

## 1. 定位与权限

| 项 | 口径 |
|---|---|
| 入口 | 左侧导航「听力工作台」（`/listening`） |
| 角色 | 仅 `currentRole === 'teacher'`（教师工作台）；学生工作台直接跳回 `/practice` |
| 权限码 | `page:listening`，只写进 `TEACHER_EXTRA`（ADMIN / SUPER_ADMIN 随之继承，学生模板没有） |
| 边界在哪 | 前端路由守卫只负责体验；**真正的权限边界在 Rust**：`listening_http_request` / `listening_keys_get` / `listening_keys_set` 三个命令都先 `require_permission("page:listening")`，学生账号直接调命令也拿不到数据 |

权限模型沿用现有 VoiceHub 式 RBAC：`有效权限 = 角色模板 ∪ 用户显式授予`，显式拒绝优先；新码已同时写入 Rust `PERMISSION_CODES / PAGE_IDS / TEACHER_EXTRA` 与 TS `PERMISSION_CODES`。

> 老安装如果管理员手工改过 `rbac_role_templates` 并存了盘，教师模板里不会自动多出 `page:listening` ——
> 在「设置 → 权限」里给 TEACHER 勾上「page:listening」即可。

## 2. 模块划分

```
ListeningView.vue            教师端页面：文本、平台路由、参数、播放器、密钥面板、历史
├── listening/providers.ts   平台能力表 + 拼各家 REST 报文 + 拆响应（纯函数）
├── listening/text.ts        断句 / 长文分块 / SSML 剥标签 / 内容哈希
├── listening/timeline.ts    逐句时间轴（ElevenLabs 字符对齐优先，其余按字数估算）
├── listening/synthesize.ts  编排：分块 → 缓存 → 平台降级 → 字节拼接
├── listening/cache.ts       IndexedDB 文本哈希缓存（不可用时退回内存）
├── listening/api.ts         Tauri invoke 封装
└── listening/codec.ts       base64 / UTF-8 / 字节拼接
src-tauri/src/listening.rs   Rust 网关：白名单 HTTP 代发 + keyring 密钥存取
```

数据流：

```
文本 ──chunkRequestText──▶ [段1, 段2…]
                            │  cacheKey = hash(provider|voice|model|speed|pitch|emotion|ssml|段文本)
                            ├─命中原生音频 Blob→ 直接用
                            └─未命中 → buildProviderRequest → listening_http_request
                                                          │（Rust：require_permission + 域名白名单）
                                                          ▼
                                            extractProviderAudio → bytes
                            ▼
                       字节拼接 → Blob URL → <audio> → 倍速 / A-B 循环 / 逐句时间轴
```

## 3. 平台接入矩阵

| 平台 | 端点 / 鉴权 | 优势 | 场景 | SSML | 时间戳 |
|---|---|---|---|---|---|
| ElevenLabs | `POST api.elevenlabs.io/v1/text-to-speech/{voice_id}/with-timestamps`，`xi-api-key` | 极高表现力，多说话人 / 情感提示 | 沉浸式故事、多角色对话 | ✗ | ✓（字符对齐） |
| Google Cloud TTS | `POST texttospeech.googleapis.com/v1/text:synthesize?key=` | 80+ 语言/方言，Chirp 3 HD | 多语种泛听、口音适应 | ✓（`input.ssml`） | ✗ |
| Azure AI Speech | `POST {region}.tts.speech.microsoft.com/cognitiveservices/v1`，`Ocp-Apim-Subscription-Key` | SSML 最强，自定义词典 | 专业术语、发音纠正 | ✓（自动包 `<speak>`） | ✗ |
| Cartesia | `POST api.cartesia.ai/tts/bytes`，`X-API-Key` + `Cartesia-Version` | <100ms 低延迟 | 实时对话、口语陪练 | ✗ | ✗ |
| Speechify | `POST api.sws.speechify.com/v1/audio/speech`，`Authorization: Bearer` | 流式 + 时间戳 | 精听跟读、逐字高亮 | ✗ | 预留 |
| 本地 GPT-SoVITS | `POST {localBaseUrl}`（默认 `127.0.0.1:9880/tts`），无需 Key | 离线推理、声音克隆 | 隐私敏感、无外网 | ✗ | ✗ |

统一请求（前端内存对象，等价于设计文档的 `POST /api/v1/tts/synthesize`）：

```ts
{
  text: '欢迎使用 AI 听力工作台…',
  provider: 'elevenlabs', voiceId: '21m00Tcm4TlvDq8ikWAM',
  model: 'eleven_multilingual_v2',
  speed: 1.0, pitch: 1.0, emotion: 'calm', ssml: false
}
```

各平台字段映射要点：

- 语速：ElevenLabs 限幅 0.7–1.2、Google 0.25–4、Cartesia 0.6–1.5；
- 音调：Google 用半音 `(pitch-1)*12`；Azure 用 `prosody pitch="±x%"`；
- 情感：ElevenLabs 写进 `voice_settings.style`；Cartesia 写 `generation_config.emotion`；
- 文本：不支持 SSML 的平台自动 `ssmlToText()` 剥标签后再发。

## 4. 听力专项能力

- **长文分块**：按句聚合到平台上限（ElevenLabs 2400 / Google 4500 / Azure 3000 / 本地 1200 字），
  超长单句按逗号或空白切；SSML 模式不自动切（切标签会破坏控制），超限直接提示。
- **文本哈希缓存**：`hashText(provider|voice|model|speed|pitch|emotion|ssml|段文本)` 作为键，
  写入 IndexedDB（`studylens-listening/audio`），最多保留 40 条；再点一次相同参数秒出。
- **自动降级**：主平台请求失败（超时 / 429 / 5xx / 解析失败）按 `DEFAULT_FALLBACK_ORDER`
  依次降级，页面标注「已降级」；可用「容灾」开关关闭。
- **倍速不变调**：`HTMLAudioElement.playbackRate`（浏览器默认 `preservesPitch`），0.75–2× 预设。
- **A-B 循环**：设 A 点 / B 点后 `timeupdate` 越界即回 A；显示当前区间并支持一键清除。
- **逐句高亮**：`buildSentenceTimings` 优先用 ElevenLabs `alignment` 的字符级起始时间，
  否则按句子字数比例估算；句子列表可点击跳转。
- **导出**：当前 Blob 直接下载 mp3。
- **历史**：缓存列表（平台标签 + 摘要 + 大小），可清空。

## 5. 安全设计

- **域名白名单**（Rust `allowed_host`）：仅 ElevenLabs / Google / `*.tts.speech.microsoft.com` / Cartesia / Speechify
  的 https 主机 + 回环地址（本地 GPT-SoVITS）；http 非回环、任意域名一律拒绝，防止把网关当通用代理。
- **密钥存放**：`listening-tts-keys` 独立 keyring 条目（与 AI 模型密钥分开），SQLite 不落明文；
  前端只保留一次读入的内存副本。
- **权限**：三个命令逐条校验 `page:listening`，与前端路由无关。
- **请求内容**：只在合成瞬间发出，无遥测；缓存留在本机 IndexedDB。

## 6. 数据库设计（可选落库，当前未启用）

现状：音频与历史在 IndexedDB，不入 SQLite。若后续要多端/可检索，建议在现有 SQLite 加三张表（与 `db.rs` 迁移脚本同风格）：

```sql
CREATE TABLE IF NOT EXISTS listening_material (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  title        TEXT NOT NULL,
  text         TEXT NOT NULL,
  provider     TEXT NOT NULL,
  voice_id     TEXT NOT NULL,
  model        TEXT NOT NULL,
  speed        REAL NOT NULL DEFAULT 1.0,
  pitch        REAL NOT NULL DEFAULT 1.0,
  emotion      TEXT NOT NULL DEFAULT 'neutral',
  ssml         INTEGER NOT NULL DEFAULT 0,
  content_hash TEXT NOT NULL,            -- 文本哈希缓存键前缀
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_listening_material_hash ON listening_material(content_hash);

CREATE TABLE IF NOT EXISTS listening_audio (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  material_id  INTEGER NOT NULL REFERENCES listening_material(id) ON DELETE CASCADE,
  content_hash TEXT NOT NULL,
  chunk_index  INTEGER NOT NULL DEFAULT 0,
  file_path    TEXT NOT NULL,            -- 相对数据目录的 mp3 路径
  bytes        INTEGER NOT NULL,
  duration_ms  INTEGER NOT NULL DEFAULT 0,
  provider     TEXT NOT NULL,
  created_at   TEXT NOT NULL,
  UNIQUE (content_hash, chunk_index)
);

CREATE TABLE IF NOT EXISTS listening_segment (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  material_id  INTEGER NOT NULL REFERENCES listening_material(id) ON DELETE CASCADE,
  seq          INTEGER NOT NULL,
  text         TEXT NOT NULL,
  start_char   INTEGER NOT NULL,
  end_char     INTEGER NOT NULL,
  start_ms     INTEGER NOT NULL DEFAULT 0,   -- 有 alignment 时写真实值
  end_ms       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_listening_segment_material ON listening_segment(material_id, seq);
```

缓存条目超过 N 条或文件损坏时按 `content_hash` 淘汰并 `media_gc` 清理孤儿文件。

## 7. 当前限制 / 后续

1. **非流式**：现在整段合成完一次性返回音频；`supportsStreaming` 已标记，后续接 WebSocket / HTTP 流式转发。
2. **时间戳**：只有 ElevenLabs 用了真实字符对齐；Speechify speech marks、Google 的 `audioConfig.enableTimePointing` 还没接。
3. **本地 GPT-SoVITS**：默认只按 `api_v2` 最小字段请求，`ref_audio_path` / `prompt_text` 需要扩展成可配置项。
4. **密钥**：教师账号能读写自己机器上的 keyring 条目；若要多教师共用一台机器，需按账号隔离条目名。
5. **题图导出**：听力音频暂未挂到题目卡片，需要单独一轮接「听力题」。

## 8. 验证

```bash
npm run type-check          # vue-tsc，0 error
npm test                    # 188 passed（含 listening.spec.ts 23 条）
npx eslint src/listening src/views/ListeningView.vue tests/unit/listening.spec.ts
```

Rust 侧改动（`listening.rs` + `main.rs` 注册 + `rbac.rs` 权限码）需在 Windows/带 WebKit 的开发机 `cargo test` 验证 ——
本沙箱无法安装 `libwebkit2gtk`，只做了纯逻辑复核与前端联调所需契约对齐。
