import { createApp } from 'vue'
import { createRouter, createWebHistory } from 'vue-router'
import App from './App.vue'
import Auth from './views/Auth.vue'
import Dashboard from './views/Dashboard.vue'
import Account from './views/Account.vue'
import { api, user } from './api'
import './style.css'
const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/login', component: Auth, meta: { public: true } },
    ...['reset', 'register', 'verify', 'signup'].map((path) => ({
      path: `/${path}`,
      component: Auth,
      meta: { public: true },
    })),
    { path: '/', component: Dashboard },
    { path: '/projects/:id', component: Dashboard },
    { path: '/projects/:id/new-development', component: Dashboard },
    { path: '/projects/:id/members', component: () => import('./views/ProjectMembers.vue') },
    { path: '/developments/:development', component: Dashboard },
    { path: '/specs/:id', component: () => import('./views/Editor.vue') },
    { path: '/implementations/:id', component: () => import('./views/Implementation.vue') },
    { path: '/implementations/:id/reviews/new', component: () => import('./views/NewReview.vue') },
    { path: '/reviews/:id', component: () => import('./views/Review.vue') },
    { path: '/settings', component: Account },
    { path: '/admin', component: Account },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
})
router.beforeEach(async (to) => {
  if (!user.value) {
    try {
      user.value = await api('/me')
    } catch {
      if (!to.meta.public) return { path: '/login', query: { next: to.fullPath } }
    }
  }
  if (to.path === '/admin' && !user.value?.admin) return '/'
})
window.addEventListener('specdesk:unauthorized', () => {
  const current = router.currentRoute.value
  if (!current.meta.public) router.replace({ path: '/login', query: { next: current.fullPath } })
})
createApp(App).use(router).mount('#app')
