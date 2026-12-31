<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { Database, Info, Library, Loader2, LogIn, LogOut, Plug, ShieldCheck, Sparkles, User, X } from 'lucide-vue-next'
import AiModelsSection from './AiModelsSection.vue'
import DataSection from './sections/DataSection.vue'
import McpSection from './sections/McpSection.vue'
import StudyLensSection from './sections/StudyLensSection.vue'
import PermissionsSection from './sections/PermissionsSection.vue'
import AboutSection from './sections/AboutSection.vue'
import { ui } from '../../store'
import { isTopOverlay, popOverlay, pushOverlay } from '../../utils/dom'
import { toast } from '../../composables/toast'
import {
  authState,
  canManagePermissions,
  currentRole,
  isTeacherConsole,
  loadStudyLensAccount,
  loginStudyLensAccount,
  logoutStudyLensAccount,
  roleBadge,
  roleLabel,
  studyLensAccount,
  studyLensAccountLoaded,
  switchStudyLensRole
} from '../../studylens/account'

/**
 * 设置弹窗：全屏遮罩 + 824×800 面板，左侧分区导航、右侧内容各自滚动。
 * 结构对齐 DeepSeek Harness 的 SettingsRoot（title/header + nav/options 网格）。
 */

type SectionKey = 'models' | 'data' | 'studylens' | 'permissions' | 'mcp' | 'about'

const allSections: { key: SectionKey; label: string; icon: typeof Sparkles; adminOnly?: boolean }[] = [
  { key: 'models', label: '模型', icon: Sparkles },
  { key: 'data', label: '本地数据', icon: Database },
  { key: 'studylens', label: 'StudyLens', icon: Library },
  { key: 'permissions', label: '权限管理', icon: ShieldCheck, adminOnly: true },
  { key: 'mcp', label: 'MCP 使用说明', icon: Plug },
  { key: 'about', label: '关于', icon: Info }
]
const sections = computed(() => allSections.filter((section) => !section.adminOnly || canManagePermissions()))

const active = ref<SectionKey>(ui.settingsSection)
const panelRef = ref<HTMLElement>()
const loginUser = ref('')
const loginPass = ref('')
const loggingIn = ref(false)
const loginError = ref('')

/** Tauri 后端返回的是字符串错误，不是 Error 实例 */
function errorText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error.trim()) return error.trim()
  return fallback
}

async function doLogin(): Promise<void> {
  if (loggingIn.value) return
  loginError.value = ''
  if (!loginUser.value.trim() || !loginPass.value) {
    loginError.value = '请输入 StudyLens 用户名和密码'
    return
  }
  loggingIn.value = true
  try {
    const account = await loginStudyLensAccount(loginUser.value.trim(), loginPass.value)
    loginPass.value = ''
    toast(`已登录 StudyLens：${account.username}`, 'success', 2600)
  } catch (error) {
    loginError.value = errorText(error, '登录失败')
  } finally {
    loggingIn.value = false
  }
}

async function doLogout(): Promise<void> {
  try {
    await logoutStudyLensAccount()
    loginPass.value = ''
    toast('已退出 StudyLens 账号', 'success', 2200)
  } catch (error) {
    toast('退出失败：' + errorText(error, '未知错误'), 'error', 4200)
  }
}

async function doSwitchRole(): Promise<void> {
  const target = currentRole.value === 'teacher' ? 'student' : 'teacher'
  try {
    const role = await switchStudyLensRole(target)
    toast(role === 'teacher' ? '已切换至教师工作台' : '已切换至学生工作台', 'success', 2400)
  } catch (error) {
    toast('切换角色失败：' + errorText(error, '未知错误'), 'error', 4200)
  }
}
const router = useRouter()
const token = Symbol('settings')
let restoreTarget: HTMLElement | null = null
let previousOverflow = ''

function close(): void {
  ui.settingsOpen = false
}

/** 清空题库后回到试卷库（原设置页的行为：回到导入视图） */
function onDataCleared(): void {
  close()
  void router.push('/papers')
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || !isTopOverlay(token)) return
  event.stopPropagation()
  close()
}

function lockScroll(): void {
  previousOverflow = document.body.style.overflow
  document.body.style.overflow = 'hidden'
}

watch(
  () => ui.settingsOpen,
  async (open) => {
    if (open) {
      active.value = ui.settingsSection
      loginError.value = ''
      void loadStudyLensAccount()
      restoreTarget = document.activeElement as HTMLElement | null
      lockScroll()
      pushOverlay(token)
      document.addEventListener('keydown', onKeydown, true)
      await nextTick()
      panelRef.value?.focus()
      return
    }
    document.removeEventListener('keydown', onKeydown, true)
    popOverlay(token)
    document.body.style.overflow = previousOverflow
    restoreTarget?.focus?.()
    restoreTarget = null
  },
  { immediate: true }
)

onMounted(() => {
  if (ui.settingsOpen) active.value = ui.settingsSection
})

onBeforeUnmount(() => {
  document.removeEventListener('keydown', onKeydown, true)
  popOverlay(token)
})
</script>

<template>
  <teleport to="body">
    <div v-if="ui.settingsOpen" class="settings-overlay">
      <div class="settings-mask" @mousedown.self="close" />
      <div ref="panelRef" class="settings-panel" role="dialog" aria-modal="true" aria-label="设置" tabindex="-1">
        <div class="settings-nav-title">设置</div>

        <div class="settings-header">
          <div class="settings-actions">
            <button class="settings-close" type="button" aria-label="关闭设置" @click="close"><X :size="16" /></button>
          </div>
        </div>

        <nav class="settings-nav">
          <div class="account-chip" :class="{ off: !studyLensAccount }">
            <div class="account-avatar">
              <User :size="15" />
            </div>
            <div class="account-meta">
              <div class="account-name">
                {{ studyLensAccount ? studyLensAccount.username : '未登录' }}
                <span v-if="studyLensAccount" class="role-badge" :class="currentRole">
                  {{ roleBadge() }} · {{ roleLabel() }}
                </span>
              </div>
              <div class="account-sub">
                {{
                  studyLensAccount
                    ? `${roleLabel()} · ${currentRole === 'teacher' ? '教师工作台' : '学生工作台'} · ${authState.effective_permissions.length} 项权限`
                    : '请先登录 StudyLens'
                }}
              </div>
            </div>
            <button
              v-if="studyLensAccount && isTeacherConsole()"
              class="account-logout"
              type="button"
              :title="currentRole === 'teacher' ? '切换到学生工作台' : '切换到教师工作台'"
              @click="doSwitchRole"
            >
              {{ currentRole === 'teacher' ? '学' : '师' }}
            </button>
            <button
              v-if="studyLensAccount"
              class="account-logout"
              type="button"
              title="退出登录"
              aria-label="退出登录"
              @click="doLogout"
            >
              <LogOut :size="14" />
            </button>
          </div>
          <div class="settings-nav-list">
            <button
              v-for="section in sections"
              :key="section.key"
              class="nav-cell"
              :class="{ active: active === section.key }"
              type="button"
              @click="active = section.key"
            >
              <component :is="section.icon" :size="16" class="nav-icon" />
              <span class="nav-label">{{ section.label }}</span>
            </button>
          </div>
        </nav>

        <div class="settings-options">
          <div v-if="!studyLensAccountLoaded" class="login-gate loading">
            <Loader2 :size="16" class="spin" /> 正在检查登录状态…
          </div>
          <div v-else-if="!studyLensAccount" class="login-gate">
            <div class="login-gate-icon"><LogIn :size="22" /></div>
            <div class="login-gate-title">请先登录 StudyLens 账号</div>
            <div class="login-gate-desc">登录后即可使用同步、共享题库与全部设置。账号与 StudyLens 手机端通用。</div>
            <div class="login-gate-form">
              <input
                v-model="loginUser"
                class="input"
                type="text"
                autocomplete="username"
                placeholder="StudyLens 用户名"
                @keyup.enter="doLogin"
              />
              <input
                v-model="loginPass"
                class="input"
                type="password"
                autocomplete="current-password"
                placeholder="密码"
                @keyup.enter="doLogin"
              />
              <button class="btn btn-primary" :disabled="loggingIn" @click="doLogin">
                <Loader2 v-if="loggingIn" :size="14" class="spin" />
                <LogIn v-else :size="14" />
                登录
              </button>
            </div>
            <div v-if="loginError" class="login-gate-error">{{ loginError }}</div>
          </div>
          <template v-else>
            <AiModelsSection v-if="active === 'models'" />
            <DataSection v-else-if="active === 'data'" @cleared="onDataCleared" />
            <StudyLensSection v-else-if="active === 'studylens'" />
            <PermissionsSection v-else-if="active === 'permissions'" />
            <McpSection v-else-if="active === 'mcp'" />
            <AboutSection v-else />
          </template>
        </div>
      </div>
    </div>
  </teleport>
</template>

<style scoped>
.settings-overlay {
  position: fixed;
  inset: 0;
  z-index: 1000;
  display: flex;
  align-items: center;
  justify-content: center;
}

.settings-mask {
  position: absolute;
  inset: 0;
  background: var(--zt-mask-1);
  backdrop-filter: var(--zt-mask-blur);
}

.settings-panel {
  position: relative;
  z-index: 1;
  display: grid;
  grid-template-columns: 212px minmax(0, 1fr);
  grid-template-rows: auto minmax(0, 1fr);
  grid-template-areas:
    'title header'
    'nav options';
  width: min(824px, calc(100vw - 48px));
  height: min(800px, calc(100vh - 48px));
  border-radius: var(--zt-radius-panel);
  overflow: hidden;
  background: var(--zt-bg-layer-2);
  box-shadow: var(--zt-shadow-prominent);
}

.settings-panel:focus {
  outline: none;
}

.settings-nav-title {
  grid-area: title;
  padding: 22px 12px 8px 24px;
  font-size: 16px;
  line-height: 24px;
  font-weight: 500;
  color: var(--zt-label-primary);
}

.settings-header {
  grid-area: header;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  height: 54px;
  padding: 20px 14px 8px 10px;
}

.settings-actions {
  min-width: 0;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  margin-left: auto;
}

.settings-close {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: var(--zt-radius-sm);
  background: transparent;
  color: var(--zt-label-primary);
  transition: background var(--zt-transition-fast);
}

.settings-close:hover {
  background: var(--zt-interactive-bg-hover);
}

.settings-nav {
  grid-area: nav;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 10px 12px 0;
}

.settings-nav-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-height: 0;
  overflow-y: auto;
}

.account-chip {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 10px;
  padding: 8px 10px;
  border: var(--zt-hairline) solid var(--zt-border-l2);
  border-radius: var(--zt-radius-md);
  background: var(--zt-bg-layer-2);
}

.account-chip.off {
  border-style: dashed;
}

.account-avatar {
  flex: none;
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 50%;
  background: var(--zt-sidebar-nav-item-active);
  color: var(--zt-label-secondary);
}

.account-meta {
  flex: 1;
  min-width: 0;
}

.account-name {
  font-size: 13px;
  line-height: 18px;
  font-weight: 500;
  color: var(--zt-label-primary);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.role-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin-left: 6px;
  padding: 0 6px;
  height: 16px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
  vertical-align: 1px;
  background: var(--zt-state-success-tertiary);
  color: var(--zt-state-success);
}

.role-badge.teacher {
  background: var(--zt-state-business-tertiary);
  color: var(--zt-state-business-primary);
}

.account-sub {
  font-size: 11px;
  line-height: 15px;
  color: var(--zt-label-tertiary);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.account-logout {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: 0;
  border-radius: var(--zt-radius-sm);
  background: transparent;
  color: var(--zt-label-secondary);
  transition: background var(--zt-transition-fast);
}

.account-logout:hover {
  background: var(--zt-interactive-bg-hover);
  color: var(--zt-label-primary);
}

.login-gate {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  margin: 56px auto 0;
  max-width: 360px;
  text-align: center;
}

.login-gate.loading {
  flex-direction: row;
  justify-content: center;
  margin-top: 80px;
  font-size: 12px;
  color: var(--zt-label-tertiary);
}

.login-gate-icon {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border-radius: 50%;
  background: var(--zt-sidebar-nav-item-active);
  color: var(--zt-state-business-primary);
}

.login-gate-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--zt-label-primary);
}

.login-gate-desc {
  font-size: 12px;
  line-height: 1.7;
  color: var(--zt-label-tertiary);
}

.login-gate-form {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  margin-top: 6px;
}

.login-gate-error {
  font-size: 12px;
  color: var(--zt-state-error);
}

.spin {
  animation: spin 0.8s linear infinite;
}

.nav-cell {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 40px;
  padding: 9px 16px 9px 12px;
  border: 0;
  border-radius: var(--zt-radius-md);
  background: transparent;
  color: var(--zt-label-primary);
  text-align: left;
  font-size: 14px;
  line-height: 22px;
  font-weight: 400;
  transition: background var(--zt-transition-fast);
}

.nav-cell:hover {
  background: var(--zt-interactive-bg-hover);
}

.nav-cell.active {
  background: var(--zt-sidebar-nav-item-active);
}

.nav-icon {
  display: flex;
  flex: none;
  color: var(--zt-label-secondary);
}

.nav-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.settings-options {
  grid-area: options;
  min-width: 0;
  min-height: 0;
  padding: 0 24px 24px;
  overflow-y: auto;
}

/* 窄窗口：面板铺满，导航转为横向可滚动条 */
@media (max-width: 767px) {
  .settings-panel {
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto auto minmax(0, 1fr);
    grid-template-areas:
      'title header'
      'nav nav'
      'options options';
    width: 100%;
    height: 100%;
    border-radius: 0;
  }

  .settings-nav-title {
    padding: 22px 0 0 16px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .settings-header {
    height: auto;
    padding: 20px 16px 0 10px;
  }

  .settings-nav {
    padding: 0;
  }

  .settings-nav-list {
    flex-direction: row;
    gap: 4px;
    padding: 12px 16px 14px;
    overflow-x: auto;
    overflow-y: hidden;
    overscroll-behavior: none;
    scrollbar-width: none;
  }

  .settings-nav-list::-webkit-scrollbar {
    display: none;
  }

  .nav-cell {
    flex: 1 0 auto;
    justify-content: center;
    min-width: 108px;
    padding: 0 14px;
  }

  .nav-label {
    flex: none;
  }

  .settings-options {
    padding: 0 16px 24px;
  }
}
</style>
