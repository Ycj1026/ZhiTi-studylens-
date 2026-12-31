<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { RefreshCw, ShieldCheck } from 'lucide-vue-next'
import { toast } from '../../../composables/toast'
import {
  authCatalog,
  authRoleTemplatesGet,
  authRoleTemplatesSet,
  authSessionsList,
  authSessionRevoke,
  authUserPermissionsSet,
  authUsersList,
  type AuthCatalog,
  type AuthSession,
  type AuthUser
} from '../../../studylens/api'
import { accountRole, authState, hasPerm, loadStudyLensAccount } from '../../../studylens/account'
import {
  PRIV_GRANT,
  PRIV_ROLE_TEMPLATE,
  ROLE_LABELS,
  ROLE_ORDER,
  type StudyLensRole
} from '../../../studylens/permissions'

/** 权限管理分区：VoiceHub 式角色模板 + 按用户显式授权/拒绝 + 会话管理。 */

const loading = ref(false)
const saving = ref(false)
const catalog = ref<AuthCatalog | null>(null)
const users = ref<AuthUser[]>([])
const templates = ref<Record<StudyLensRole, string[]>>({
  USER: [],
  TEACHER: [],
  ADMIN: [],
  SUPER_ADMIN: ['*']
})
const sessions = ref<AuthSession[]>([])
const drafts = ref<Record<string, { role: StudyLensRole; text: string }>>({})

const canGrant = () => hasPerm(PRIV_GRANT)
const canEditTemplates = () => hasPerm(PRIV_ROLE_TEMPLATE)
const canListUsers = () => hasPerm('users:read')

function errText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error.trim()) return error.trim()
  return fallback
}

function draftFor(user: AuthUser): { role: StudyLensRole; text: string } {
  if (!drafts.value[user.username]) {
    drafts.value[user.username] = {
      role: user.role,
      text: user.permissions.length ? user.permissions.join('\n') : ''
    }
  }
  return drafts.value[user.username]
}

async function refresh(): Promise<void> {
  loading.value = true
  try {
    catalog.value = await authCatalog()
    if (canEditTemplates()) {
      const res = await authRoleTemplatesGet()
      templates.value = res.templates
    } else {
      templates.value = catalog.value.templates
    }
    if (canListUsers()) {
      users.value = await authUsersList()
      drafts.value = {}
    }
    if (hasPerm('priv:admin-console')) {
      sessions.value = await authSessionsList()
    }
  } catch (error) {
    toast('加载权限信息失败：' + errText(error, '未知错误'), 'error', 4500)
  } finally {
    loading.value = false
  }
}

async function saveUser(user: AuthUser): Promise<void> {
  const draft = draftFor(user)
  const raw = draft.text
    .split(/[\s,，;；]+/)
    .map((s) => s.trim())
    .filter(Boolean)
  const explicit = raw.length ? raw : null
  saving.value = true
  try {
    const updated = await authUserPermissionsSet(user.username, draft.role === user.role ? null : draft.role, explicit)
    const index = users.value.findIndex((item) => item.username === user.username)
    if (index >= 0) users.value[index] = updated
    delete drafts.value[user.username]
    toast(
      `已更新 ${user.username} 的权限${updated.username === authState.value.username ? '，当前会话需重新登录' : ''}`,
      'success',
      3200
    )
    await loadStudyLensAccount(true)
  } catch (error) {
    toast('保存权限失败：' + errText(error, '未知错误'), 'error', 5200)
  } finally {
    saving.value = false
  }
}

function toggleTemplateCode(role: StudyLensRole, code: string): void {
  if (role === 'SUPER_ADMIN') return
  const list = [...(templates.value[role] ?? [])]
  const index = list.indexOf(code)
  if (index >= 0) list.splice(index, 1)
  else list.push(code)
  templates.value = { ...templates.value, [role]: list }
}

async function saveTemplates(): Promise<void> {
  saving.value = true
  try {
    await authRoleTemplatesSet(templates.value)
    await refresh()
    toast('角色权限模板已保存，已立即生效', 'success', 3200)
  } catch (error) {
    toast('保存模板失败：' + errText(error, '未知错误'), 'error', 5200)
  } finally {
    saving.value = false
  }
}

async function revokeSession(session: AuthSession): Promise<void> {
  try {
    await authSessionRevoke(session.id)
    toast('已撤销会话', 'success', 2200)
    await refresh()
    await loadStudyLensAccount(true)
  } catch (error) {
    toast('撤销失败：' + errText(error, '未知错误'), 'error', 4200)
  }
}

function formatTime(secs: number): string {
  if (!secs) return '—'
  return new Date(secs * 1000).toLocaleString('zh-CN', { hour12: false })
}

onMounted(refresh)
</script>

<template>
  <div class="section perm-section">
    <div class="row">
      <div class="row-main">
        <div class="row-title">权限总览</div>
        <div class="hint">
          当前身份 {{ ROLE_LABELS[accountRole] }} · 有效权限 {{ authState.effective_permissions.length }} 项
          <span v-if="authState.permissions">· 含显式授权/拒绝</span>
          <span v-else>· 跟随角色模板</span>
        </div>
      </div>
      <div class="row-actions">
        <button class="btn btn-sm" :disabled="loading" @click="refresh">
          <RefreshCw v-if="loading" :size="13" class="spin" />
          <RefreshCw v-else :size="13" /> 刷新
        </button>
      </div>
    </div>

    <div v-if="authState.effective_permissions.length" class="perm-chips">
      <span v-for="code in authState.effective_permissions" :key="code" class="perm-chip">{{ code }}</span>
    </div>

    <template v-if="canListUsers()">
      <div class="row perm-block">
        <div class="row-main">
          <div class="row-title">账号权限</div>
          <div class="hint">
            角色模板之外可逐用户显式授予或拒绝（<code>!</code> 前缀拒绝，<code>域:*</code>
            通配）；留空表示跟随角色模板。修改会使目标账号会话失效。
          </div>
        </div>
      </div>
      <div v-for="user in users" :key="user.username" class="user-card">
        <div class="user-head">
          <div class="user-name">{{ user.username }}</div>
          <span class="user-role" :class="user.role.toLowerCase()">{{ ROLE_LABELS[user.role] }}</span>
          <span class="hint">v{{ user.tokenVersion }} · {{ user.status }}</span>
        </div>
        <div class="user-form">
          <select v-model="draftFor(user).role" class="input" :disabled="!canGrant() || user.role === 'SUPER_ADMIN'">
            <option v-for="role in ROLE_ORDER" :key="role" :value="role" :disabled="role === 'SUPER_ADMIN'">
              {{ ROLE_LABELS[role] }}
            </option>
          </select>
          <textarea
            v-model="draftFor(user).text"
            class="input perm-textarea"
            rows="2"
            placeholder="留空跟随角色模板；每行一个权限码，如 content:write 或 !system:secrets"
            :disabled="!canGrant()"
          />
          <button class="btn btn-sm btn-primary" :disabled="!canGrant() || saving" @click="saveUser(user)">
            <ShieldCheck :size="13" /> 保存
          </button>
        </div>
      </div>
    </template>

    <template v-if="catalog && canEditTemplates()">
      <div class="row perm-block">
        <div class="row-main">
          <div class="row-title">角色权限模板</div>
          <div class="hint">
            <code>priv:*</code> 为站点级安全阀，不能移出最后一个持有者；超级管理员固定持有 <code>*</code>。
          </div>
        </div>
        <div class="row-actions">
          <button class="btn btn-sm btn-primary" :disabled="saving" @click="saveTemplates">保存模板</button>
        </div>
      </div>
      <div v-for="role in ROLE_ORDER" :key="role" class="template-card">
        <div class="template-head">
          <span class="user-role" :class="role.toLowerCase()">{{ ROLE_LABELS[role] }}</span>
          <span class="hint">{{ role }} · {{ templates[role]?.length ?? 0 }} 项</span>
        </div>
        <div v-if="role === 'SUPER_ADMIN'" class="perm-chips">
          <span class="perm-chip">*（全权通配，新增权限码自动放行）</span>
        </div>
        <div v-else class="template-grid">
          <label v-for="code in catalog.codes" :key="code" class="template-code">
            <input
              type="checkbox"
              :checked="(templates[role] ?? []).includes(code)"
              @change="toggleTemplateCode(role, code)"
            />
            <span>{{ code }}</span>
          </label>
        </div>
      </div>
    </template>

    <template v-if="sessions.length">
      <div class="row perm-block">
        <div class="row-main">
          <div class="row-title">本机登录会话</div>
          <div class="hint">会话可随时撤销；账号角色或显式权限变更后旧会话自动失效。</div>
        </div>
      </div>
      <div v-for="session in sessions" :key="session.id" class="session-row">
        <div>
          <div class="session-name">{{ session.username }} · {{ session.role }}</div>
          <div class="hint">{{ formatTime(session.created_at) }} → {{ formatTime(session.expires_at) }}</div>
        </div>
        <button class="btn btn-sm" :disabled="session.revoked_at !== null" @click="revokeSession(session)">
          {{ session.revoked_at !== null ? '已撤销' : '撤销' }}
        </button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.perm-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.perm-block {
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px solid var(--zt-border);
}
.perm-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}
.perm-chip {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 10.5px;
  padding: 2px 6px;
  border-radius: 5px;
  background: var(--zt-surface-muted, #f4efe6);
  color: var(--zt-label-secondary);
}
.user-card,
.template-card {
  border: 1px solid var(--zt-border);
  border-radius: 10px;
  padding: 10px 12px;
  background: var(--zt-surface, #fffdf8);
}
.user-head,
.template-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}
.user-name {
  font-weight: 600;
  font-size: 13px;
}
.user-role {
  font-size: 10.5px;
  font-weight: 600;
  padding: 1px 7px;
  border-radius: 999px;
  background: #efe8dc;
  color: #7c5b3e;
}
.user-role.admin {
  background: #f6e2d8;
  color: #b45333;
}
.user-role.super_admin {
  background: #d97757;
  color: #fff;
}
.user-form {
  display: grid;
  grid-template-columns: 130px 1fr auto;
  gap: 8px;
  align-items: start;
}
.perm-textarea {
  resize: vertical;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 11px;
}
.template-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(148px, 1fr));
  gap: 4px 8px;
  max-height: 170px;
  overflow-y: auto;
}
.template-code {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11px;
  color: var(--zt-label-secondary);
  cursor: pointer;
}
.template-code code,
.hint code {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.session-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--zt-border);
  border-radius: 8px;
}
.session-name {
  font-size: 12.5px;
  font-weight: 600;
}
</style>
