/**
 * VoiceHub 式权限口径（前端仅用于界面展示，权威判定始终在 Rust 后端）。
 * 有效权限 = 角色模板 ∪ 用户显式授予，显式拒绝优先；支持 `*` / `域:*` 通配。
 */

export type StudyLensRole = 'USER' | 'TEACHER' | 'ADMIN' | 'SUPER_ADMIN'
export type WorkspaceRole = 'student' | 'teacher'

export const ROLE_ORDER: StudyLensRole[] = ['USER', 'TEACHER', 'ADMIN', 'SUPER_ADMIN']

export const ROLE_LABELS: Record<StudyLensRole, string> = {
  USER: '学生',
  TEACHER: '教师',
  ADMIN: '管理员',
  SUPER_ADMIN: '全权用户'
}

export const ROLE_BADGES: Record<StudyLensRole, string> = {
  USER: '学',
  TEACHER: '师',
  ADMIN: '管',
  SUPER_ADMIN: '全权'
}

export const PRIV_ADMIN_CONSOLE = 'priv:admin-console'
export const PRIV_ROLE_TEMPLATE = 'priv:role-template'
export const PRIV_GRANT = 'priv:grant'

export const PROTECTED_PRIV_CODES = [PRIV_ADMIN_CONSOLE, PRIV_ROLE_TEMPLATE, PRIV_GRANT]

export const PERMISSION_CODES: string[] = [
  PRIV_ADMIN_CONSOLE,
  PRIV_ROLE_TEMPLATE,
  PRIV_GRANT,
  'content:read',
  'content:write',
  'content:delete',
  'content:import',
  'content:export',
  'practice:read',
  'practice:write',
  'practice:reset',
  'cards:read',
  'cards:write',
  'cards:delete',
  'cards:plan',
  'classroom:read',
  'classroom:write',
  'classroom:delete',
  'users:read',
  'users:write',
  'users:assign-role',
  'users:grant',
  'users:reset-password',
  'sync:read',
  'sync:write',
  'sync:manage',
  'system:read',
  'system:write',
  'system:secrets',
  'system:storage',
  'system:mcp',
  'permissions:read',
  'page:library',
  'page:papers',
  'page:listening',
  'page:practice',
  'page:cards',
  'page:classroom',
  'page:users',
  'page:settings',
  'page:permissions'
]

/** 与 Rust PERMISSION_READ_DEPENDENCIES 保持一致 */
export const READ_DEPENDENCIES: Record<string, string[]> = {
  'content:read': ['content:write', 'content:delete', 'content:import', 'content:export'],
  'practice:read': ['practice:write', 'practice:reset'],
  'cards:read': ['cards:write', 'cards:delete', 'cards:plan'],
  'classroom:read': ['classroom:write', 'classroom:delete'],
  'users:read': ['users:write', 'users:assign-role', 'users:grant', 'users:reset-password'],
  'sync:read': ['sync:write', 'sync:manage'],
  'system:read': ['system:write', 'system:secrets', 'system:storage', 'system:mcp'],
  'permissions:read': [PRIV_ROLE_TEMPLATE, PRIV_GRANT]
}

function matches(token: string, code: string): boolean {
  if (token === '*') return true
  if (token.endsWith(':*')) return code.startsWith(token.slice(0, -1))
  return token === code
}

export function isPermissionDenied(perms: readonly string[], code: string): boolean {
  return perms.some((token) => token.startsWith('!') && matches(token.slice(1), code))
}

export function hasPermission(perms: readonly string[], code: string): boolean {
  if (!PERMISSION_CODES.includes(code)) return false
  if (isPermissionDenied(perms, code)) return false
  if (perms.some((token) => !token.startsWith('!') && matches(token, code))) return true
  return (READ_DEPENDENCIES[code] ?? []).some((dep) => hasPermission(perms, dep))
}

export function canAccessAdminConsole(perms: readonly string[]): boolean {
  return hasPermission(perms, PRIV_ADMIN_CONSOLE)
}

export function normalizeRole(raw?: string | null): StudyLensRole {
  const upper = (raw ?? '').trim().toUpperCase()
  if (upper === 'SUPER_ADMIN' || upper === 'OWNER' || upper === 'ROOT') return 'SUPER_ADMIN'
  if (upper === 'ADMIN' || upper === 'ADMINISTRATOR') return 'ADMIN'
  if (upper === 'TEACHER') return 'TEACHER'
  return 'USER'
}

export function codeDomain(code: string): string {
  return code.split(':')[0] ?? ''
}
