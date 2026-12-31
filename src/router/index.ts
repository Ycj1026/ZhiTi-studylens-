import { createRouter, createWebHashHistory } from 'vue-router'
import { currentRole } from '../studylens/account'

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
    { path: '/:pathMatch(.*)*', redirect: '/practice' }
  ]
})

const teacherPrefixes = ['/papers', '/library']

router.beforeEach((to) => {
  if (currentRole.value === 'student' && teacherPrefixes.some((prefix) => to.path.startsWith(prefix))) {
    return '/practice'
  }
  return true
})
