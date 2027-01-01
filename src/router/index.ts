import { createRouter, createWebHashHistory } from 'vue-router'
import { currentRole, hasPerm } from '../studylens/account'

/** Tauri 自定义协议下没有服务端路由，使用 hash 模式最稳。 */
export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    {
      path: '/',
      redirect: () => (currentRole.value === 'teacher' ? '/papers' : '/practice')
    },
    { path: '/papers', name: 'papers', component: () => import('../views/PapersView.vue') },
    { path: '/papers/:paperId/cut', name: 'cut', component: () => import('../views/CutView.vue') },
    { path: '/library', name: 'library', component: () => import('../views/BankView.vue') },
    { path: '/practice', name: 'practice', component: () => import('../views/PracticeView.vue') },
    { path: '/listening', name: 'listening', component: () => import('../views/ListeningView.vue') },
    { path: '/:pathMatch(.*)*', redirect: '/practice' }
  ]
})

/** 前端路由守卫仅用于体验；真正的权限边界在 Rust 命令层按权限码强制校验。 */
router.beforeEach((to) => {
  if (currentRole.value === 'student') {
    return '/practice'
  }
  if (to.path.startsWith('/papers') && !hasPerm('content:write')) {
    return '/practice'
  }
  if (to.path === '/library' && !hasPerm('content:read')) {
    return '/practice'
  }
  // AI 听力工作台：仅教师工作台 + page:listening 权限
  if (to.path.startsWith('/listening') && (currentRole.value !== 'teacher' || !hasPerm('page:listening'))) {
    return currentRole.value === 'teacher' ? '/papers' : '/practice'
  }
  return true
})
