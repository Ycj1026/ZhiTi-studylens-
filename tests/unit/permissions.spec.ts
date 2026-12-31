import { describe, expect, it } from 'vitest'
import {
  canAccessAdminConsole,
  hasPermission,
  isPermissionDenied,
  normalizeRole,
  PERMISSION_CODES,
  PRIV_ADMIN_CONSOLE,
  PRIV_GRANT,
  PRIV_ROLE_TEMPLATE,
  type StudyLensRole
} from '../../src/studylens/permissions'

const templates: Record<StudyLensRole, string[]> = {
  USER: [
    'content:read',
    'practice:read',
    'practice:write',
    'practice:reset',
    'cards:read',
    'cards:write',
    'cards:delete',
    'cards:plan',
    'sync:read',
    'page:library',
    'page:practice',
    'page:cards'
  ],
  TEACHER: [
    PRIV_ADMIN_CONSOLE,
    'content:write',
    'content:delete',
    'content:import',
    'content:export',
    'classroom:read',
    'classroom:write',
    'classroom:delete',
    'page:papers',
    'page:classroom'
  ],
  ADMIN: ['users:read', 'users:write', 'users:assign-role', 'system:read', 'system:write', 'permissions:read'],
  SUPER_ADMIN: ['*']
}

describe('VoiceHub 式权限判定', () => {
  it('归一化旧角色与新角色', () => {
    expect(normalizeRole('student')).toBe('USER')
    expect(normalizeRole('teacher')).toBe('TEACHER')
    expect(normalizeRole('ADMIN')).toBe('ADMIN')
    expect(normalizeRole('u')).toBe('USER')
    expect(normalizeRole('SUPER_ADMIN')).toBe('SUPER_ADMIN')
  })

  it('四级角色逐级授权且全权用户覆盖全部权限码', () => {
    const user = [...templates.USER, ...templates.TEACHER]
    const teacher = [...templates.USER, ...templates.TEACHER]
    const admin = [...teacher, ...templates.ADMIN]

    expect(canAccessAdminConsole(templates.USER)).toBe(false)
    expect(hasPermission(templates.USER, 'practice:write')).toBe(true)
    expect(hasPermission(templates.USER, 'content:write')).toBe(false)
    expect(hasPermission(teacher, 'content:write')).toBe(true)
    expect(hasPermission(teacher, 'users:read')).toBe(false)
    expect(hasPermission(admin, 'users:read')).toBe(true)
    expect(hasPermission(admin, PRIV_GRANT)).toBe(false)
    expect(hasPermission(admin, PRIV_ROLE_TEMPLATE)).toBe(false)
    for (const code of PERMISSION_CODES) {
      expect(hasPermission(templates.SUPER_ADMIN, code)).toBe(true)
    }
    expect(user.length).toBeGreaterThan(0)
  })

  it('显式拒绝优先于通配与读依赖', () => {
    const perms = ['*', '!content:write', PRIV_GRANT]
    expect(hasPermission(perms, 'users:read')).toBe(true)
    expect(hasPermission(perms, 'content:write')).toBe(false)
    expect(hasPermission(perms, 'content:read')).toBe(true)
    expect(isPermissionDenied(perms, 'content:write')).toBe(true)
    expect(isPermissionDenied(perms, 'content:read')).toBe(false)
  })

  it('目录外的权限码一律判为无权限', () => {
    expect(hasPermission(['*'], 'drop:database')).toBe(false)
  })
})
