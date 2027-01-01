import { invoke, isTauri } from '@tauri-apps/api/core'
import type { ListeningHttpPayload, ListeningHttpResponse } from './types'

/**
 * Rust 侧 TTS 网关封装：
 * - 请求由 Rust 代发（绕开 WebView CORS，域名白名单在 Rust 侧强制）；
 * - 密钥存系统凭据管理器（keyring，条目 listening-tts-keys），前端只拿内存副本。
 */

export async function listeningHttpRequest(payload: ListeningHttpPayload): Promise<ListeningHttpResponse> {
  if (!isTauri()) throw new Error('听力工作台需要在桌面端（Tauri）内运行')
  return invoke<ListeningHttpResponse>('listening_http_request', { payload })
}

export async function listeningKeysGet(): Promise<Record<string, string>> {
  if (!isTauri()) return {}
  const raw = await invoke<Record<string, unknown> | null>('listening_keys_get')
  const out: Record<string, string> = {}
  for (const [key, value] of Object.entries(raw ?? {})) {
    if (typeof value === 'string' && value.trim()) out[key] = value
  }
  return out
}

export async function listeningKeysSet(keys: Record<string, string>): Promise<void> {
  if (!isTauri()) throw new Error('听力工作台需要在桌面端（Tauri）内运行')
  const cleaned: Record<string, string> = {}
  for (const [key, value] of Object.entries(keys)) {
    if (value.trim()) cleaned[key] = value.trim()
  }
  await invoke<void>('listening_keys_set', { keys: cleaned })
}
