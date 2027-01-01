/**
 * 文本哈希缓存：同一（平台+声线+参数+文本）只合成一次。
 *
 * 存储优先 IndexedDB（WebView2 内置，可存 Blob），不可用时退回内存 Map。
 * 缓存条目按时间淘汰，保留最近 MAX_RECORDS 条，避免把磁盘撑爆。
 */

import type { ListeningHistoryItem, TtsProviderId } from './types'

export interface CacheRecord extends ListeningHistoryItem {
  blob: Blob
  mime: string
}

const DB_NAME = 'studylens-listening'
const STORE_NAME = 'audio'
const DB_VERSION = 1
const MAX_RECORDS = 40

function openDb(): Promise<IDBDatabase | null> {
  if (typeof indexedDB === 'undefined') return Promise.resolve(null)
  return new Promise((resolve) => {
    try {
      const request = indexedDB.open(DB_NAME, DB_VERSION)
      request.onupgradeneeded = () => {
        const db = request.result
        if (!db.objectStoreNames.contains(STORE_NAME)) db.createObjectStore(STORE_NAME, { keyPath: 'key' })
      }
      request.onsuccess = () => resolve(request.result)
      request.onerror = () => resolve(null)
    } catch {
      resolve(null)
    }
  })
}

function txDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve) => {
    tx.oncomplete = () => resolve()
    tx.onerror = () => resolve()
    tx.onabort = () => resolve()
  })
}

export class AudioCache {
  private memory = new Map<string, CacheRecord>()
  private dbPromise: Promise<IDBDatabase | null> | null = null
  private readonly maxRecords: number

  constructor(maxRecords = MAX_RECORDS) {
    this.maxRecords = maxRecords
  }

  private db(): Promise<IDBDatabase | null> {
    if (!this.dbPromise) this.dbPromise = openDb()
    return this.dbPromise
  }

  async get(key: string): Promise<CacheRecord | undefined> {
    const hit = this.memory.get(key)
    if (hit) return hit
    const db = await this.db()
    if (!db) return undefined
    const record = await new Promise<CacheRecord | undefined>((resolve) => {
      try {
        const request = db.transaction(STORE_NAME, 'readonly').objectStore(STORE_NAME).get(key)
        request.onsuccess = () => resolve(request.result as CacheRecord | undefined)
        request.onerror = () => resolve(undefined)
      } catch {
        resolve(undefined)
      }
    })
    if (record) this.memory.set(key, record)
    return record
  }

  async put(record: CacheRecord): Promise<void> {
    this.memory.set(record.key, record)
    const db = await this.db()
    if (db) {
      try {
        const tx = db.transaction(STORE_NAME, 'readwrite')
        tx.objectStore(STORE_NAME).put(record)
        await txDone(tx)
      } catch {
        /* 写入失败只影响持久化，内存副本仍可用 */
      }
    }
    await this.prune()
  }

  async list(limit = 20): Promise<ListeningHistoryItem[]> {
    const merged = new Map<string, ListeningHistoryItem>()
    for (const [key, record] of this.memory) merged.set(key, this.strip(record))
    const db = await this.db()
    if (db) {
      const rows = await new Promise<CacheRecord[]>((resolve) => {
        try {
          const request = db.transaction(STORE_NAME, 'readonly').objectStore(STORE_NAME).getAll()
          request.onsuccess = () => resolve((request.result as CacheRecord[]) ?? [])
          request.onerror = () => resolve([])
        } catch {
          resolve([])
        }
      })
      for (const row of rows) if (!merged.has(row.key)) merged.set(row.key, this.strip(row))
    }
    return [...merged.values()].sort((a, b) => b.createdAt - a.createdAt).slice(0, limit)
  }

  async clear(): Promise<void> {
    this.memory.clear()
    const db = await this.db()
    if (!db) return
    try {
      const tx = db.transaction(STORE_NAME, 'readwrite')
      tx.objectStore(STORE_NAME).clear()
      await txDone(tx)
    } catch {
      /* 忽略 */
    }
  }

  private strip(record: CacheRecord): ListeningHistoryItem {
    return {
      key: record.key,
      text: record.text,
      provider: record.provider as TtsProviderId,
      voiceId: record.voiceId,
      createdAt: record.createdAt,
      durationSec: record.durationSec,
      bytes: record.bytes
    }
  }

  private async prune(): Promise<void> {
    if (this.memory.size <= this.maxRecords) return
    const sorted = [...this.memory.values()].sort((a, b) => b.createdAt - a.createdAt)
    const dropped = sorted.slice(this.maxRecords)
    const db = await this.db()
    for (const record of dropped) {
      this.memory.delete(record.key)
      if (!db) continue
      try {
        const tx = db.transaction(STORE_NAME, 'readwrite')
        tx.objectStore(STORE_NAME).delete(record.key)
        await txDone(tx)
      } catch {
        /* 忽略 */
      }
    }
  }
}

export const audioCache = new AudioCache()
