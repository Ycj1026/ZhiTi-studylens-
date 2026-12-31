import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { StudyLensRole, WorkspaceRole } from './permissions'
export type { StudyLensRole, WorkspaceRole } from './permissions'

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

export interface StudyLensAccount {
  username: string
  logged_in_at: string
  role?: StudyLensRole
}

export interface AuthState {
  username: string
  role: StudyLensRole
  permissions: string[] | null
  effective_permissions: string[]
  accessible_pages: string[]
  workspace: WorkspaceRole
  is_logged_in: boolean
  session_expires_at: number
}

export interface LoginResult extends AuthState {}

export interface AuthCatalog {
  codes: string[]
  roles: StudyLensRole[]
  protected: string[]
  templates: Record<StudyLensRole, string[]>
  pages: string[]
}

export interface AuthUser {
  username: string
  role: StudyLensRole
  permissions: string[]
  status: string
  tokenVersion: number
  created: string
  email: string
}

export interface AuthSession {
  id: string
  username: string
  role: string
  created_at: number
  expires_at: number
  revoked_at: number | null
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

export function loginStudyLens(username: string, password: string): Promise<LoginResult> {
  return invoke<LoginResult>('studylens_login', { username, password })
}

export function roleCurrent(): Promise<AuthState> {
  return invoke<AuthState>('role_current')
}

export function roleSwitch(targetRole: WorkspaceRole): Promise<AuthState> {
  return invoke<AuthState>('role_switch', { targetRole })
}

export function logoutStudyLens(): Promise<void> {
  return invoke<void>('studylens_logout')
}

export function authCatalog(): Promise<AuthCatalog> {
  return invoke<AuthCatalog>('auth_catalog')
}

export function authRoleTemplatesGet(): Promise<{ templates: Record<StudyLensRole, string[]> }> {
  return invoke<{ templates: Record<StudyLensRole, string[]> }>('auth_role_templates_get')
}

export function authRoleTemplatesSet(
  templates: Record<StudyLensRole, string[]>
): Promise<Record<StudyLensRole, string[]>> {
  return invoke<Record<StudyLensRole, string[]>>('auth_role_templates_set', { templates })
}

export function authUsersList(): Promise<AuthUser[]> {
  return invoke<AuthUser[]>('auth_users_list')
}

export function authUserPermissionsSet(
  username: string,
  role?: StudyLensRole | null,
  permissions?: string[] | null
): Promise<AuthUser> {
  return invoke<AuthUser>('auth_user_permissions_set', { username, role, permissions })
}

export function authSessionsList(): Promise<AuthSession[]> {
  return invoke<AuthSession[]>('auth_sessions_list')
}

export function authSessionRevoke(sessionId: string): Promise<void> {
  return invoke<void>('auth_session_revoke', { sessionId })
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
