import { ref } from 'vue'
import { repository } from '../services/repository'
import {
  loginStudyLens,
  logoutStudyLens,
  roleCurrent,
  roleSwitch,
  type RoleState,
  type StudyLensAccount,
  type StudyLensRole
} from './api'

/**
 * StudyLens 账号与角色状态（全局共享）：
 * 设置弹窗顶部展示当前账号与「学 / 师」角色，未登录时整个设置页要求先登录；
 * role 来自 StudyLens 账号库 users.enc 的 role 字段，工作台切换由 Rust 侧强校验。
 */

export const ACCOUNT_SETTING_KEY = 'studylens_account'
export const ROLE_CHANGED_EVENT = 'studylens:role-changed'

export const studyLensAccount = ref<StudyLensAccount | null>(null)
export const studyLensAccountLoaded = ref(false)
export const currentRole = ref<StudyLensRole>('student')
export const accountRole = ref<StudyLensRole>('student')

function applyRoleState(state: RoleState): void {
  currentRole.value = state.role
  accountRole.value = state.account_role
  if (studyLensAccount.value) {
    studyLensAccount.value = { ...studyLensAccount.value, role: state.role }
  }
}

export async function loadStudyLensAccount(force = false): Promise<StudyLensAccount | null> {
  if (studyLensAccountLoaded.value && !force) return studyLensAccount.value
  try {
    studyLensAccount.value = (await repository.getSetting<StudyLensAccount>(ACCOUNT_SETTING_KEY)) ?? null
    const state = await roleCurrent()
    applyRoleState(state)
  } catch {
    try {
      studyLensAccount.value = (await repository.getSetting<StudyLensAccount>(ACCOUNT_SETTING_KEY)) ?? null
    } catch {
      studyLensAccount.value = null
    }
    currentRole.value = studyLensAccount.value?.role ?? 'student'
    accountRole.value = currentRole.value
  }
  studyLensAccountLoaded.value = true
  return studyLensAccount.value
}

export async function loginStudyLensAccount(username: string, password: string): Promise<StudyLensAccount> {
  const result = await loginStudyLens(username, password)
  await loadStudyLensAccount(true)
  return (
    studyLensAccount.value ?? {
      username: result.username,
      role: result.role,
      logged_in_at: ''
    }
  )
}

export async function switchStudyLensRole(target: StudyLensRole): Promise<StudyLensRole> {
  const state = await roleSwitch(target)
  applyRoleState(state)
  window.dispatchEvent(new CustomEvent(ROLE_CHANGED_EVENT, { detail: state }))
  return state.role
}

export async function logoutStudyLensAccount(): Promise<void> {
  await logoutStudyLens()
  await loadStudyLensAccount(true)
  currentRole.value = 'student'
  accountRole.value = 'student'
  window.dispatchEvent(new CustomEvent(ROLE_CHANGED_EVENT))
}
