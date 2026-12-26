import { createVaporApp } from 'vue'
import { RouterLink, RouterView } from 'vue-router/experimental/vapor'
import App from './App.vue'
import router from './router'
import { initTheme, loadSite, restoreSession } from './composables/useSite'
import 'katex/dist/katex.min.css'
import './styles/main.css'
import './styles/landing.css'
import './styles/vanblog.css'
import './styles/vanblog-post.css'
import './styles/admin.css'
import './styles/editor.css'
import './styles/login.css'

initTheme()
loadSite()
restoreSession()

const app = createVaporApp(App)
app.use(router)
app.component('RouterLink', RouterLink)
app.component('RouterView', RouterView)
app.mount('#app')
