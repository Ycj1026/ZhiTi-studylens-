import { ref } from 'vue'
import { repository } from '../services/repository'
import { loginStudyLens, logoutStudyLens, type StudyLensAccount } from './api'

/**
 * StudyLens 账号状态（全局共享）：
 * 设置弹窗顶部展示当前账号，未登录时整个设置页要求先登录；
 * StudyLens 分区的云同步与「共享题库」共用同一份账号状态。
 */

export const ACCOUNT_SETTING_KEY = 'studylens_account'

export const studyLensAccount = ref<StudyLensAccount | null>(null)
export const studyLensAccountLoaded = ref(false)

export async function loadStudyLensAccount(force = false): Promise<StudyLensAccount | null> {
  if (studyLensAccountLoaded.value && !force) return studyLensAccount.value
  try {
    studyLensAccount.value = (await repository.getSetting<StudyLensAccount>(ACCOUNT_SETTING_KEY)) ?? null
  } catch {
    studyLensAccount.value = null
  }
  studyLensAccountLoaded.value = true
  return studyLensAccount.value
}

export async function loginStudyLensAccount(username: string, password: string): Promise<StudyLensAccount> {
  const result = await loginStudyLens(username, password)
  await loadStudyLensAccount(true)
  return studyLensAccount.value ?? { username: result.username, logged_in_at: '' }
}

export async function logoutStudyLensAccount(): Promise<void> {
  await logoutStudyLens()
  await loadStudyLensAccount(true)
}
