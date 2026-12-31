import { ref } from 'vue'
import { repository } from '../services/repository'
import {
  loginStudyLens,
  logoutStudyLens,
  roleCurrent,
  roleSwitch,
  type AuthState,
  type StudyLensAccount,
  type WorkspaceRole
} from './api'
import {
  canAccessAdminConsole,
  hasPermission,
  normalizeRole,
  ROLE_BADGES,
  ROLE_LABELS,
  PRIV_GRANT,
  PRIV_ROLE_TEMPLATE,
  type StudyLensRole
} from './permissions'

/**
 * StudyLens 账号与分权状态（全局共享）：
 * 权限来自账号库 users.enc 的角色模板 + 显式授权/拒绝，Rust 侧对每个命令强制校验；
 * 工作台视图（student/teacher）只决定默认入口，不授予或剥夺任何权限。
 */

export const ACCOUNT_SETTING_KEY = 'studylens_account'
export const ROLE_CHANGED_EVENT = 'studylens:role-changed'

export const authState = ref<AuthState>({
  username: '',
  role: 'USER',
  permissions: null,
  effective_permissions: [],
  accessible_pages: [],
  workspace: 'student',
  is_logged_in: false,
  session_expires_at: 0
})
export const studyLensAccount = ref<StudyLensAccount | null>(null)
export const studyLensAccountLoaded = ref(false)
export const currentRole = ref<WorkspaceRole>('student')
export const accountRole = ref<StudyLensRole>('USER')

function applyAuthState(state: AuthState): void {
  authState.value = state
  currentRole.value = state.workspace
  accountRole.value = normalizeRole(state.role)
  if (state.is_logged_in) {
    studyLensAccount.value = {
      username: state.username,
      role: accountRole.value,
      logged_in_at: studyLensAccount.value?.logged_in_at ?? ''
    }
  } else {
    studyLensAccount.value = null
  }
}

export function hasPerm(code: string): boolean {
  return hasPermission(authState.value.effective_permissions, code)
}

export function isTeacherConsole(): boolean {
  return canAccessAdminConsole(authState.value.effective_permissions)
}

export function canManagePermissions(): boolean {
  return hasPerm(PRIV_GRANT) || hasPerm(PRIV_ROLE_TEMPLATE)
}

export function roleLabel(): string {
  return ROLE_LABELS[accountRole.value]
}

export function roleBadge(): string {
  return ROLE_BADGES[accountRole.value]
}

export async function loadStudyLensAccount(force = false): Promise<StudyLensAccount | null> {
  if (studyLensAccountLoaded.value && !force) return studyLensAccount.value
  try {
    const state = await roleCurrent()
    applyAuthState(state)
    if (state.is_logged_in) {
      const cached = await repository.getSetting<StudyLensAccount>(ACCOUNT_SETTING_KEY)
      if (studyLensAccount.value) {
        studyLensAccount.value.logged_in_at = cached?.logged_in_at ?? ''
      }
    }
  } catch {
    try {
      studyLensAccount.value = (await repository.getSetting<StudyLensAccount>(ACCOUNT_SETTING_KEY)) ?? null
    } catch {
      studyLensAccount.value = null
    }
    accountRole.value = normalizeRole(studyLensAccount.value?.role)
    currentRole.value = 'student'
  }
  studyLensAccountLoaded.value = true
  return studyLensAccount.value
}

export async function loginStudyLensAccount(username: string, password: string): Promise<StudyLensAccount> {
  const result = await loginStudyLens(username, password)
  applyAuthState(result)
  studyLensAccountLoaded.value = true
  window.dispatchEvent(new CustomEvent(ROLE_CHANGED_EVENT, { detail: result }))
  return (
    studyLensAccount.value ?? {
      username: result.username,
      role: result.role,
      logged_in_at: ''
    }
  )
}

export async function switchStudyLensRole(target: WorkspaceRole): Promise<WorkspaceRole> {
  const state = await roleSwitch(target)
  applyAuthState(state)
  window.dispatchEvent(new CustomEvent(ROLE_CHANGED_EVENT, { detail: state }))
  return state.workspace
}

export async function logoutStudyLensAccount(): Promise<void> {
  await logoutStudyLens()
  await loadStudyLensAccount(true)
  currentRole.value = 'student'
  accountRole.value = 'USER'
  window.dispatchEvent(new CustomEvent(ROLE_CHANGED_EVENT))
}
