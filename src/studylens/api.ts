import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

/**
 * StudyLens 集成（共享题库 / 账号 / 云同步）的 Tauri 命令封装。
 * 所有网络请求都在 Rust 侧完成：Gitee 内容接口在境内可直连，避免 WebView CORS 限制。
 */

export interface StudyLensChunk {
  path: string
  grade: string
  subject: string
  part: number
  parts: number
  count: number
  bytes: number
}

export interface StudyLensCatalog {
  version?: number
  source?: string
  total?: number
  chunks: StudyLensChunk[]
}

export interface SharedSubjectMeta {
  grade: string
  subject: string
  paper_id: number
  count: number
  imported: number
  updated: number
  updated_at: string
}

export interface SharedImportResult {
  paper_id: number
  imported: number
  updated: number
  skipped: number
  total: number
}

export type StudyLensRole = 'student' | 'teacher'

export interface StudyLensAccount {
  username: string
  logged_in_at: string
  role?: StudyLensRole
}

export interface RoleState {
  username: string | null
  role: StudyLensRole
  account_role: StudyLensRole
}

export interface StudyLensProgress {
  stage: 'catalog' | 'download' | 'import' | 'done'
  current: number
  total: number
  message: string
}

export interface CloudEnvelope {
  updated_at?: string
  data?: {
    sharedSubjects?: Record<string, SharedSubjectMeta>
    [key: string]: unknown
  } | null
}

export function fetchCatalog(): Promise<StudyLensCatalog> {
  return invoke<StudyLensCatalog>('studylens_catalog')
}

export function importSharedSubject(grade: string, subject: string): Promise<SharedImportResult> {
  return invoke<SharedImportResult>('studylens_import_shared', { grade, subject })
}

export function removeSharedSubject(grade: string, subject: string): Promise<void> {
  return invoke<void>('studylens_remove_shared', { grade, subject })
}

export function loginStudyLens(username: string, password: string): Promise<{ username: string; role: StudyLensRole }> {
  return invoke<{ username: string; role: StudyLensRole }>('studylens_login', { username, password })
}

export function roleCurrent(): Promise<RoleState> {
  return invoke<RoleState>('role_current')
}

export function roleSwitch(targetRole: StudyLensRole): Promise<RoleState> {
  return invoke<RoleState>('role_switch', { targetRole })
}

export function logoutStudyLens(): Promise<void> {
  return invoke<void>('studylens_logout')
}

export function pushCloud(data: Record<string, unknown>): Promise<{ updated_at: string }> {
  return invoke<{ updated_at: string }>('studylens_cloud_push', { data })
}

export function pullCloud(): Promise<CloudEnvelope | null> {
  return invoke<CloudEnvelope | null>('studylens_cloud_pull')
}

export function onStudyLensProgress(callback: (progress: StudyLensProgress) => void): Promise<UnlistenFn> {
  return listen<StudyLensProgress>('studylens-progress', (event) => callback(event.payload))
}
