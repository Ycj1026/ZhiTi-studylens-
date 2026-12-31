import { describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'

const hoisted = vi.hoisted(() => ({
  state: {
    settings: { ai: null as unknown },
    papers: [{ id: 1 }],
    questions: [{ id: 1 }, { id: 2 }],
    knowledge: [{ id: 1 }, { id: 2 }, { id: 3 }]
  },
  ui: { settingsOpen: true, helpOpen: false, settingsSection: 'models' as string },
  dbInfo: {
    dataDir: 'C:/zhiti-data',
    schemaVersion: 3,
    counts: { papers: 1, questions: 2, knowledge: 3 },
    size: { db: 1024, media: 2048, files: 4096, total: 7168 }
  }
}))

vi.mock('../../src/store', () => ({
  state: hoisted.state,
  ui: hoisted.ui,
  reloadStore: vi.fn(async () => {}),
  refreshStore: vi.fn(async () => {}),
  security: { keyStorage: 'none' },
  aiCredentialMask: () => null,
  aiKeyFor: () => '',
  aiModelLabel: () => '选择模型',
  aiRoute: () => null,
  saveAiProvider: vi.fn(async () => {}),
  removeAiProvider: vi.fn(async () => {}),
  selectAiModel: vi.fn(async () => {}),
  saveAiTemperature: vi.fn(async () => {})
}))

vi.mock('../../src/services/repository', () => ({
  repository: {
    mediaGc: vi.fn(async () => ({ removed: 0, bytes: 0 })),
    clearLibrary: vi.fn(async () => {}),
    getSetting: vi.fn(async () => undefined)
  }
}))

vi.mock('../../src/utils/storage', () => ({
  getDbInfo: vi.fn(async () => hoisted.dbInfo),
  getStorageState: vi.fn(async () => ({ dataDir: 'C:/zhiti-data' })),
  changeDataDir: vi.fn(),
  backupData: vi.fn(),
  openDataDir: vi.fn()
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }))

vi.mock('../../src/utils/mcp', () => ({
  MCP_TOOLS: [{ name: 'paper_list', summary: '列出全部试卷' }],
  buildInstallPrompt: () => '安装提示词',
  copyText: vi.fn(async () => true),
  getMcpStatus: vi.fn(async () => ({
    enabled: true,
    running: true,
    port: 39217,
    token: 'abcdef1234567890abcdef1234567890',
    endpoint: 'http://127.0.0.1:39217/mcp',
    error: ''
  })),
  setMcpEnabled: vi.fn(async () => ({
    enabled: false,
    running: false,
    port: 39217,
    token: 'abcdef1234567890abcdef1234567890',
    endpoint: 'http://127.0.0.1:39217/mcp',
    error: ''
  })),
  regenerateMcpToken: vi.fn()
}))

vi.mock('vue-router', () => ({ useRouter: () => ({ push: vi.fn(), replace: vi.fn() }) }))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => {})
}))

vi.mock('../../src/studylens/api', () => ({
  fetchCatalog: vi.fn(async () => ({
    total: 2,
    chunks: [{ path: 'a.json', grade: '未分年级', subject: '物理', part: 1, parts: 1, count: 2, bytes: 2048 }]
  })),
  importSharedSubject: vi.fn(),
  removeSharedSubject: vi.fn(),
  loginStudyLens: vi.fn(),
  logoutStudyLens: vi.fn(),
  roleCurrent: vi.fn(async () => ({ is_logged_in: false })),
  roleSwitch: vi.fn(),
  authCatalog: vi.fn(async () => ({ codes: [], roles: [], protected: [], templates: {}, pages: [] })),
  authRoleTemplatesGet: vi.fn(async () => ({ templates: {} })),
  authRoleTemplatesSet: vi.fn(),
  authUsersList: vi.fn(async () => []),
  authUserPermissionsSet: vi.fn(),
  authSessionsList: vi.fn(async () => []),
  authSessionRevoke: vi.fn(),
  pushCloud: vi.fn(),
  pullCloud: vi.fn(),
  onStudyLensProgress: vi.fn(async () => () => {})
}))

vi.mock('../../src/studylens/account', async () => {
  const { ref } = await import('vue')
  const authState = ref({
    username: 'tester',
    role: 'USER',
    permissions: null,
    effective_permissions: [] as string[],
    accessible_pages: [] as string[],
    workspace: 'student',
    is_logged_in: true,
    session_expires_at: 0
  })
  const studyLensAccount = ref<{
    username: string
    logged_in_at: string
    role?: 'USER' | 'TEACHER' | 'ADMIN' | 'SUPER_ADMIN'
  } | null>({
    username: 'tester',
    logged_in_at: ''
  })
  const studyLensAccountLoaded = ref(true)
  const currentRole = ref<'student' | 'teacher'>('student')
  const accountRole = ref<'USER' | 'TEACHER' | 'ADMIN' | 'SUPER_ADMIN'>('USER')
  return {
    ACCOUNT_SETTING_KEY: 'studylens_account',
    studyLensAccount,
    studyLensAccountLoaded,
    currentRole,
    accountRole,
    authState,
    hasPerm: vi.fn(() => false),
    isTeacherConsole: vi.fn(() => currentRole.value === 'teacher'),
    canManagePermissions: vi.fn(() => false),
    roleLabel: vi.fn(() => '教师'),
    roleBadge: vi.fn(() => '师'),
    loadStudyLensAccount: vi.fn(async () => studyLensAccount.value),
    loginStudyLensAccount: vi.fn(async (username: string) => {
      studyLensAccount.value = { username, logged_in_at: '' }
      return studyLensAccount.value
    }),
    logoutStudyLensAccount: vi.fn(async () => {
      studyLensAccount.value = null
    }),
    switchStudyLensRole: vi.fn(async () => currentRole.value)
  }
})

import SettingsDialog from '../../src/components/settings/SettingsDialog.vue'
import { accountRole, authState, currentRole, studyLensAccount, switchStudyLensRole } from '../../src/studylens/account'
import { normalizeAiSettings } from '../../src/ai'

function mountSettings() {
  hoisted.state.settings = { ai: normalizeAiSettings(undefined) }
  return mount(SettingsDialog, { global: { stubs: { teleport: true } } })
}

describe('设置弹窗分区导航', () => {
  it('默认显示模型分区，左侧提供五个导航项', () => {
    const wrapper = mountSettings()
    const navLabels = wrapper.findAll('.nav-cell').map((item) => item.text())
    expect(navLabels).toEqual(['模型', '本地数据', 'StudyLens', 'MCP 使用说明', '关于'])
    expect(wrapper.findAll('.nav-cell')[0].classes()).toContain('active')
    expect(wrapper.text()).toContain('默认模型')
    expect(wrapper.text()).toContain('添加模型提供商')
    expect(wrapper.text()).toContain('还没有服务商')
  })

  it('切换到本地数据分区', async () => {
    const wrapper = mountSettings()
    await wrapper.findAll('.nav-cell')[1].trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('数据存放目录')
    expect(wrapper.text()).toContain('C:/zhiti-data')
    expect(wrapper.text()).not.toContain('添加模型提供商')
  })

  it('切换到 StudyLens 分区并显示共享题库', async () => {
    const wrapper = mountSettings()
    await wrapper.findAll('.nav-cell')[2].trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('共享题库')
    expect(wrapper.text()).toContain('未分年级 · 物理')
    expect(wrapper.text()).toContain('云端同步')
    expect(wrapper.text()).toContain('tester')
  })

  it('切换到 MCP 分区并显示端点与工具清单', async () => {
    const wrapper = mountSettings()
    await wrapper.findAll('.nav-cell')[3].trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('http://127.0.0.1:39217/mcp')
    expect(wrapper.text()).toContain('paper_list')
    expect(wrapper.text()).toContain('复制提示词')
  })

  it('切换到关于分区并显示版本信息', async () => {
    const wrapper = mountSettings()
    await wrapper.findAll('.nav-cell')[4].trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('应用标识')
    expect(wrapper.text()).toContain('com.studysi.zhiti')
    expect(wrapper.text()).toContain('模型配置提示')
  })

  it('未登录时打开设置先要求登录，登录后显示设置内容', async () => {
    studyLensAccount.value = null
    const wrapper = mountSettings()
    await flushPromises()
    expect(wrapper.text()).toContain('请先登录 StudyLens 账号')
    expect(wrapper.text()).not.toContain('默认模型')
    const inputs = wrapper.findAll('.login-gate-form input')
    await inputs[0].setValue('alice')
    await inputs[1].setValue('secret')
    await wrapper.get('.login-gate-form .btn').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('alice')
    expect(wrapper.text()).toContain('默认模型')
    wrapper.unmount()
  })

  it('教师账号显示学/师角色徽标并可切换工作台', async () => {
    studyLensAccount.value = { username: 'ycj', logged_in_at: '', role: 'TEACHER' }
    accountRole.value = 'TEACHER'
    currentRole.value = 'teacher'
    authState.value.effective_permissions = ['priv:admin-console', 'content:write']
    const wrapper = mountSettings()
    await flushPromises()
    expect(wrapper.find('.role-badge').text()).toContain('师')
    expect(wrapper.text()).toContain('教师工作台')
    const buttons = wrapper.findAll('.account-logout')
    expect(buttons.length).toBe(2)
    await buttons[0].trigger('click')
    await flushPromises()
    expect(switchStudyLensRole).toHaveBeenCalledWith('student')
    wrapper.unmount()
  })
})
