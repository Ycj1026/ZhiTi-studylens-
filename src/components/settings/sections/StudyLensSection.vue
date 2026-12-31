<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { CloudDownload, CloudUpload, Download, Loader2, LogIn, LogOut, RefreshCw, Trash2 } from 'lucide-vue-next'
import AppModal from '../../AppModal.vue'
import { refreshStore, state } from '../../../store'
import { repository } from '../../../services/repository'
import { toast } from '../../../composables/toast'
import {
  fetchCatalog,
  importSharedSubject,
  loginStudyLens,
  logoutStudyLens,
  onStudyLensProgress,
  pullCloud,
  pushCloud,
  removeSharedSubject,
  type SharedSubjectMeta,
  type StudyLensAccount,
  type StudyLensCatalog
} from '../../../studylens/api'

/**
 * 设置弹窗「StudyLens」分区：
 * - 共享题库：浏览 StudyLens 共享题库（按年段/科目），一键导入/增量同步到知题本地题库；
 * - 账号：复用 StudyLens 账号，登录后可在多台电脑间同步共享题库订阅清单。
 */

interface SubjectGroup {
  key: string
  grade: string
  subject: string
  count: number
  parts: number
  bytes: number
  meta?: SharedSubjectMeta
}

const catalog = ref<StudyLensCatalog | null>(null)
const catalogError = ref('')
const loadingCatalog = ref(false)
const metas = ref<Record<string, SharedSubjectMeta>>({})
const account = ref<StudyLensAccount | null>(null)
const busyKey = ref('')
const progress = ref<{ current: number; total: number; message: string } | null>(null)
const syncing = ref(false)

const loginUser = ref('')
const loginPass = ref('')
const loggingIn = ref(false)
const loginError = ref('')
const pendingRemove = ref<SubjectGroup | null>(null)

const subjects = computed<SubjectGroup[]>(() => {
  const map = new Map<string, SubjectGroup>()
  for (const chunk of catalog.value?.chunks ?? []) {
    const key = `${chunk.grade}|${chunk.subject}`
    const group = map.get(key) ?? {
      key,
      grade: chunk.grade,
      subject: chunk.subject,
      count: 0,
      parts: 0,
      bytes: 0,
      meta: metas.value[key]
    }
    group.count += chunk.count ?? 0
    group.parts += 1
    group.bytes += chunk.bytes ?? 0
    group.meta = metas.value[key]
    map.set(key, group)
  }
  return Array.from(map.values()).sort((a, b) => b.count - a.count)
})

const totalCount = computed(() => catalog.value?.total ?? subjects.value.reduce((sum, item) => sum + item.count, 0))
const importedCount = computed(() => subjects.value.filter((item) => item.meta).length)
const progressPercent = computed(() => {
  if (!progress.value || !progress.value.total) return 0
  return Math.min(100, Math.round((progress.value.current / progress.value.total) * 100))
})

let unlisten: (() => void) | null = null

function formatCount(value: number): string {
  return value.toLocaleString('zh-CN')
}

function formatSize(bytes: number): string {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}

function formatTime(value: string): string {
  if (!value) return ''
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return date.toLocaleString('zh-CN', { hour12: false })
}

async function loadMeta(): Promise<void> {
  try {
    metas.value = (await repository.getSetting<Record<string, SharedSubjectMeta>>('studylens_shared_subjects')) ?? {}
  } catch {
    metas.value = {}
  }
}

async function loadAccount(): Promise<void> {
  try {
    account.value = (await repository.getSetting<StudyLensAccount>('studylens_account')) ?? null
  } catch {
    account.value = null
  }
}

async function loadCatalog(force = false): Promise<void> {
  if (loadingCatalog.value) return
  if (catalog.value && !force) return
  loadingCatalog.value = true
  catalogError.value = ''
  try {
    catalog.value = await fetchCatalog()
  } catch (error) {
    catalogError.value = (error as Error).message || '读取共享题库目录失败'
  } finally {
    loadingCatalog.value = false
  }
}

async function syncSubject(group: SubjectGroup): Promise<void> {
  if (busyKey.value) return
  busyKey.value = group.key
  progress.value = { current: 0, total: 1, message: `准备同步 ${group.grade} · ${group.subject}` }
  try {
    const result = await importSharedSubject(group.grade, group.subject)
    await loadMeta()
    await refreshStore()
    toast(
      `已同步「${group.grade} · ${group.subject}」：新增 ${result.imported} 题，更新 ${result.updated} 题`,
      'success',
      4200
    )
  } catch (error) {
    toast('同步共享题库失败：' + ((error as Error).message || '未知错误'), 'error', 5200)
  } finally {
    busyKey.value = ''
    progress.value = null
  }
}

async function confirmRemove(): Promise<void> {
  const target = pendingRemove.value
  if (!target) return
  busyKey.value = target.key
  try {
    await removeSharedSubject(target.grade, target.subject)
    pendingRemove.value = null
    await loadMeta()
    await refreshStore()
    toast(`已移除「${target.grade} · ${target.subject}」的本地导入`, 'success', 3200)
  } catch (error) {
    toast('移除失败：' + ((error as Error).message || '未知错误'), 'error', 4600)
  } finally {
    busyKey.value = ''
  }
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
    const result = await loginStudyLens(loginUser.value.trim(), loginPass.value)
    loginPass.value = ''
    await loadAccount()
    toast(`已登录 StudyLens：${result.username}`, 'success', 3000)
  } catch (error) {
    loginError.value = (error as Error).message || '登录失败'
  } finally {
    loggingIn.value = false
  }
}

async function doLogout(): Promise<void> {
  try {
    await logoutStudyLens()
    await loadAccount()
    toast('已退出 StudyLens 账号', 'success', 2400)
  } catch (error) {
    toast('退出失败：' + ((error as Error).message || '未知错误'), 'error', 4200)
  }
}

async function cloudPush(): Promise<void> {
  if (syncing.value) return
  syncing.value = true
  try {
    await loadMeta()
    const result = await pushCloud({ sharedSubjects: metas.value })
    toast(`已同步到云端（${formatTime(result.updated_at)}）`, 'success', 3200)
  } catch (error) {
    toast('上传同步失败：' + ((error as Error).message || '未知错误'), 'error', 4800)
  } finally {
    syncing.value = false
  }
}

async function cloudPull(): Promise<void> {
  if (syncing.value) return
  syncing.value = true
  try {
    const envelope = await pullCloud()
    const remote = envelope?.data?.sharedSubjects ?? {}
    const keys = Object.keys(remote)
    if (!keys.length) {
      toast('云端暂无可恢复的共享题库订阅', 'info', 3000)
      return
    }
    const missing = keys.filter((key) => !metas.value[key])
    for (const key of missing) {
      const item = remote[key]
      if (!item?.grade || !item?.subject) continue
      progress.value = {
        current: Object.keys(remote).indexOf(key),
        total: keys.length,
        message: `恢复 ${item.grade} · ${item.subject}`
      }
      await importSharedSubject(item.grade, item.subject)
    }
    await loadMeta()
    await refreshStore()
    toast(
      missing.length ? `已从云端恢复 ${missing.length} 个共享题库订阅` : '云端订阅均已在本机，无需恢复',
      'success',
      3800
    )
  } catch (error) {
    toast('从云端恢复失败：' + ((error as Error).message || '未知错误'), 'error', 4800)
  } finally {
    syncing.value = false
    progress.value = null
  }
}

onMounted(async () => {
  unlisten = await onStudyLensProgress((event) => {
    progress.value = { current: event.current, total: event.total, message: event.message }
  })
  await Promise.all([loadMeta(), loadAccount(), loadCatalog()])
})

onBeforeUnmount(() => {
  unlisten?.()
})

// 供模板展示题库总数（避免未使用变量告警）
const questionTotal = computed(() => state.questions.length)
</script>

<template>
  <div class="section">
    <p class="hint">
      接入 StudyLens 共享题库与账号：把共享题库按年段 / 科目导入知题本地题库，导入后可直接筛选、组卷与导出。
    </p>

    <div class="sl-head">
      <div>
        <div class="row-title">共享题库</div>
        <div class="hint">
          共 {{ formatCount(totalCount) }} 题 · {{ subjects.length }} 个科目分类 · 已导入 {{ importedCount }} 个
        </div>
      </div>
      <div class="row-actions">
        <span class="hint">本地题库 {{ formatCount(questionTotal) }} 题</span>
        <button class="btn btn-sm" :disabled="loadingCatalog" @click="loadCatalog(true)">
          <Loader2 v-if="loadingCatalog" :size="13" class="spin" />
          <RefreshCw v-else :size="13" />
          刷新目录
        </button>
      </div>
    </div>

    <div v-if="catalogError" class="error-line">{{ catalogError }}</div>

    <div v-if="progress" class="progress-box">
      <div class="progress-text">{{ progress.message }}</div>
      <div class="progress-track">
        <div class="progress-bar" :style="{ width: progressPercent + '%' }" />
      </div>
    </div>

    <div v-if="subjects.length" class="subject-list">
      <div v-for="group in subjects" :key="group.key" class="subject-row">
        <div class="subject-main">
          <div class="subject-title">
            {{ group.grade }} · {{ group.subject }}
            <span class="subject-badge" :class="{ on: group.meta }">{{ group.meta ? '已导入' : '未导入' }}</span>
          </div>
          <div class="hint">
            {{ formatCount(group.count) }} 题 · {{ group.parts }} 个分片 · {{ formatSize(group.bytes) }}
            <template v-if="group.meta"> · 上次同步 {{ formatTime(group.meta.updated_at) }}</template>
          </div>
        </div>
        <div class="row-actions">
          <button
            class="btn btn-sm"
            :class="{ 'btn-primary': !group.meta }"
            :disabled="!!busyKey"
            @click="syncSubject(group)"
          >
            <Loader2 v-if="busyKey === group.key" :size="13" class="spin" />
            <Download v-else :size="13" />
            {{ group.meta ? '增量同步' : '导入题库' }}
          </button>
          <button v-if="group.meta" class="btn btn-ghost btn-sm" :disabled="!!busyKey" @click="pendingRemove = group">
            <Trash2 :size="13" /> 移除
          </button>
        </div>
      </div>
    </div>
    <div v-else-if="loadingCatalog" class="empty-line"><Loader2 :size="14" class="spin" /> 正在读取共享题库目录…</div>
    <div v-else class="empty-line">暂无可导入的共享题库分类</div>

    <div class="sl-head account-head">
      <div>
        <div class="row-title">StudyLens 账号</div>
        <div class="hint">使用 StudyLens 手机端的同一账号，多台电脑间同步共享题库订阅</div>
      </div>
    </div>

    <div v-if="account" class="account-box">
      <div class="account-line">
        <span class="account-name">已登录：{{ account.username }}</span>
        <div class="row-actions">
          <button class="btn btn-sm" :disabled="syncing" @click="cloudPush">
            <Loader2 v-if="syncing" :size="13" class="spin" />
            <CloudUpload v-else :size="13" />
            同步到云端
          </button>
          <button class="btn btn-sm" :disabled="syncing" @click="cloudPull">
            <CloudDownload :size="13" /> 从云端恢复
          </button>
          <button class="btn btn-ghost btn-sm" :disabled="syncing" @click="doLogout"><LogOut :size="13" /> 退出</button>
        </div>
      </div>
    </div>
    <div v-else class="login-box">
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
      <button class="btn btn-primary btn-sm" :disabled="loggingIn" @click="doLogin">
        <Loader2 v-if="loggingIn" :size="13" class="spin" />
        <LogIn v-else :size="13" />
        登录
      </button>
    </div>
    <div v-if="loginError" class="error-line">{{ loginError }}</div>

    <div class="tips-block">
      <div class="row-title">说明</div>
      <ul class="tips">
        <li>
          共享题库来自 StudyLens 共享仓库，导入的题目会生成一份「StudyLens 共享题库 · 年段 ·
          科目」试卷，可在题库里筛选与导出。
        </li>
        <li>重复点击「增量同步」只更新已有题目，不会产生重复题；移除只删除本地导入，不影响云端共享题库。</li>
        <li>账号登录只校验 StudyLens 账号库；同步内容是共享题库订阅清单，不包含 API 密钥与本地题目。</li>
      </ul>
    </div>

    <AppModal v-if="pendingRemove" title="移除共享题库导入？" :z-index="1100" @close="pendingRemove = null">
      <template #description>
        将删除「{{ pendingRemove.grade }} · {{ pendingRemove.subject }}」在知题本地的
        {{ formatCount(pendingRemove.count) }} 道题。
      </template>
      <div class="hint">云端共享题库不受影响，之后可以再次导入。</div>
      <template #actions>
        <button class="btn" :disabled="!!busyKey" @click="pendingRemove = null">取消</button>
        <button class="btn btn-danger" :disabled="!!busyKey" @click="confirmRemove">
          <Loader2 v-if="busyKey" :size="14" class="spin" />
          确认移除
        </button>
      </template>
    </AppModal>
  </div>
</template>

<style scoped>
.section {
  display: flex;
  flex-direction: column;
}

.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--zt-label-tertiary);
}

.row-title {
  font-size: 13px;
  font-weight: 500;
  line-height: 1.5;
  color: var(--zt-label-primary);
}

.row-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.sl-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 14px;
  padding-top: 12px;
  border-top: var(--zt-hairline) solid var(--zt-border-l2);
}

.account-head {
  margin-bottom: 4px;
}

.error-line {
  margin-top: 8px;
  font-size: 12px;
  color: var(--zt-state-error);
}

.progress-box {
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: var(--zt-radius-md);
  background: var(--zt-bg-module-platform);
}

.progress-text {
  font-size: 12px;
  color: var(--zt-label-secondary);
}

.progress-track {
  margin-top: 8px;
  height: 4px;
  border-radius: 999px;
  background: var(--zt-border-l2);
  overflow: hidden;
}

.progress-bar {
  height: 100%;
  border-radius: 999px;
  background: var(--zt-state-business-primary);
  transition: width 0.2s ease;
}

.subject-list {
  margin-top: 10px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.subject-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 12px;
  border: var(--zt-hairline) solid var(--zt-border-l2);
  border-radius: var(--zt-radius-md);
  background: var(--zt-bg-layer-2);
}

.subject-main {
  min-width: 0;
}

.subject-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  font-weight: 500;
  color: var(--zt-label-primary);
}

.subject-badge {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 400;
  color: var(--zt-label-tertiary);
  background: var(--zt-bg-module-platform);
}

.subject-badge.on {
  color: var(--zt-state-success);
  background: var(--zt-state-success-tertiary);
}

.empty-line {
  margin-top: 12px;
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--zt-label-tertiary);
}

.account-box,
.login-box {
  margin-top: 10px;
  padding: 12px;
  border: var(--zt-hairline) solid var(--zt-border-l2);
  border-radius: var(--zt-radius-md);
}

.login-box {
  display: flex;
  align-items: center;
  gap: 8px;
}

.login-box .input {
  flex: 1;
  min-width: 0;
}

.account-line {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.account-name {
  font-size: 13px;
  color: var(--zt-label-primary);
}

.tips-block {
  margin-top: 14px;
  padding-top: 12px;
  border-top: var(--zt-hairline) solid var(--zt-border-l2);
}

.tips {
  margin: 8px 0 0;
  padding-left: 18px;
  color: var(--zt-label-secondary);
  font-size: 12.5px;
  line-height: 1.9;
}

.spin {
  animation: spin 0.8s linear infinite;
}
</style>
