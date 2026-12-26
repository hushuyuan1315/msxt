<script setup vapor lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, setToken, type AuthUser, type SlideResult } from '@/api'
import SlideCaptcha from '@/components/SlideCaptcha.vue'
import PasswordInput from '@/components/PasswordInput.vue'
import { authConfig, clearSession, notify, settings, user, loadSite } from '@/composables/useSite'
import { ADMIN_ENTRY } from '@/config'

type LoginTab = 'password' | 'email'
const router = useRouter()
const tab = ref<LoginTab>('password')
const username = ref('')
const password = ref('')
const captcha = ref<{ id: string; image: string } | null>(null)
const captchaCode = ref('')
const loading = ref(false)
const error = ref('')

const emailPrefix = ref('')
const emailSuffix = ref('@163.com')
const emailCode = ref('')
const countdown = ref(0)
const emailLoading = ref(false)
const emailSending = ref(false)
const slideShow = ref(false)
const turnstileToken = ref('')
const turnstileSiteKey = ref('')
const mailEnabled = ref(true)
let timer: ReturnType<typeof setInterval> | null = null

const suffixOptions = ['@163.com', '@qq.com', '@gmail.com', '@outlook.com', '@foxmail.com']
const fullEmail = computed(() => {
  const prefix = emailPrefix.value.trim()
  return prefix ? prefix + emailSuffix.value : ''
})

onMounted(async () => {
  clearSession()
  // 静态快照已含实时站点密钥：平时 0 次额外 Worker 请求；
  // 仅当快照过期缺密钥时才回源一次，避免「前端不渲染、后端强制校验」死锁。
  await loadSite()
  if (!authConfig.value.turnstile_site_key) {
    try {
      const live = await api.securityStatus()
      authConfig.value = { ...authConfig.value, ...live }
    } catch {
      // 快照兜底
    }
  }
  mailEnabled.value = authConfig.value.mail_enabled
  turnstileSiteKey.value = authConfig.value.turnstile_site_key
  if (turnstileSiteKey.value) loadTurnstile(turnstileSiteKey.value)
  loadCaptcha()
})

function switchTab(next: LoginTab) {
  tab.value = next
  error.value = ''
}

async function loadCaptcha() {
  captchaCode.value = ''
  try {
    captcha.value = await api.captcha()
  } catch {
    captcha.value = null
  }
}

let turnstileWidgetId: string | undefined

type TurnstileApi = {
  render: (el: string, opts: Record<string, unknown>) => string
  reset: (id?: string) => void
  getResponse: (id?: string) => string | undefined
}
const turnstileApi = () =>
  (window as unknown as { turnstile?: TurnstileApi }).turnstile

function currentTurnstileToken(): string | undefined {
  const token = turnstileApi()?.getResponse?.(turnstileWidgetId) || turnstileToken.value
  return token || undefined
}

function resetTurnstile() {
  turnstileToken.value = ''
  try {
    turnstileApi()?.reset?.(turnstileWidgetId)
  } catch {
    // 忽略重置异常，下次渲染时重新获取
  }
}

function loadTurnstile(sitekey: string) {
  const run = () => {
    const api = turnstileApi()
    if (!api) return
    turnstileWidgetId = api.render('#turnstile-box', {
      sitekey,
      callback: (token: string) => {
        turnstileToken.value = token
      },
      'expired-callback': () => {
        turnstileToken.value = ''
        resetTurnstile()
      },
      'error-callback': () => {
        error.value = '人机验证加载失败，请检查网络后刷新页面'
      },
    })
  }
  if (turnstileApi()) {
    run()
    return
  }
  const script = document.createElement('script')
  script.src = 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit'
  script.async = true
  script.onload = run
  script.onerror = () => {
    error.value = '人机验证脚本加载失败，请确认网络可访问 challenges.cloudflare.com'
  }
  document.head.appendChild(script)
}

function finishLogin(token: string, info: AuthUser) {
  setToken(token)
  user.value = info
  notify('欢迎回来，' + info.display_name, 'success')
  const redirect = typeof router.currentRoute.value.query.redirect === 'string'
    ? router.currentRoute.value.query.redirect
    : ADMIN_ENTRY
  router.push(redirect.startsWith(ADMIN_ENTRY) ? redirect : ADMIN_ENTRY)
}

async function submit() {
  error.value = ''
  if (!captcha.value || !captchaCode.value.trim()) {
    error.value = '请输入图形验证码'
    return
  }
  loading.value = true
  try {
    const res = await api.login({
      username: username.value.trim(),
      password: password.value,
      captcha_id: captcha.value.id,
      captcha_code: captchaCode.value.trim(),
      turnstile_token: currentTurnstileToken(),
    })
    finishLogin(res.token, res.user)
  } catch (e) {
    const msg = e instanceof Error ? e.message : '登录失败'
    error.value = msg
    // 已锁定时不再刷新图形验证码或重置 Turnstile，省掉额外请求
    if (!/锁定|频繁|429/.test(msg)) {
      // Turnstile token 一次性：失败后重置组件，让下一次提交拿到新 token
      resetTurnstile()
      loadCaptcha()
    }
  } finally {
    loading.value = false
  }
}

function startCountdown() {
  countdown.value = 60
  if (timer) clearInterval(timer)
  timer = setInterval(() => {
    countdown.value -= 1
    if (countdown.value <= 0 && timer) {
      clearInterval(timer)
      timer = null
    }
  }, 1000)
}

function requestEmailCode() {
  error.value = ''
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(fullEmail.value)) {
    error.value = '请输入完整的邮箱地址'
    return
  }
  slideShow.value = true
}

async function onSlideSuccess(result: SlideResult) {
  slideShow.value = false
  emailSending.value = true
  error.value = ''
  try {
    const res = await api.sendEmailCode({
      email: fullEmail.value,
      slide_token: result.token,
      slide_offset: result.offset,
      slide_trace: result.trace,
      turnstile_token: currentTurnstileToken(),
    })
    notify(res.message || '验证码已发送', 'success')
    startCountdown()
  } catch (e) {
    error.value = e instanceof Error ? e.message : '验证码发送失败'
    resetTurnstile()
  } finally {
    emailSending.value = false
  }
}

async function submitEmail() {
  error.value = ''
  if (!emailCode.value.trim()) {
    error.value = '请输入邮箱验证码'
    return
  }
  emailLoading.value = true
  try {
    const res = await api.emailLogin({
      email: fullEmail.value,
      code: emailCode.value.trim(),
      turnstile_token: turnstileToken.value || undefined,
    })
    finishLogin(res.token, res.user)
  } catch (e) {
    error.value = e instanceof Error ? e.message : '邮箱登录失败'
  } finally {
    emailLoading.value = false
  }
}
</script>

<template>
  <div class="login-wrap">
    <div class="login-card">
      <div class="login-head">
        <div class="login-brand">
          <span class="brand-mark">✦</span>
          <div class="login-brand-text">
            <h1>{{ settings.site_title }} · 管理后台</h1>
            <p>安全登录 · 守护每一份创作</p>
          </div>
        </div>
      </div>

      <div class="login-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'password'"
          :class="{ active: tab === 'password' }"
          @click="switchTab('password')"
        >
          账号密码
        </button>
        <button
          v-if="mailEnabled"
          type="button"
          role="tab"
          :aria-selected="tab === 'email'"
          :class="{ active: tab === 'email' }"
          @click="switchTab('email')"
        >
          邮箱验证码
        </button>
      </div>

      <form v-if="tab === 'password'" class="login-form" @submit.prevent="submit">
        <label class="field">
          <span>用户名</span>
          <input v-model="username" type="text" autocomplete="username" placeholder="请输入用户名" required />
        </label>
        <label class="field">
          <span>密码</span>
          <PasswordInput v-model="password" autocomplete="current-password" placeholder="请输入密码" required />
        </label>
        <div class="field">
          <span>图形验证码</span>
          <div class="captcha-row">
            <input v-model="captchaCode" type="text" maxlength="6" placeholder="请输入字符" autocomplete="off" required />
            <button v-if="captcha" type="button" class="captcha-img-btn" title="点击刷新验证码" @click="loadCaptcha">
              <img :src="captcha.image" alt="图形验证码" />
            </button>
            <button v-else type="button" class="captcha-placeholder" @click="loadCaptcha">刷新</button>
          </div>
          <small class="field-tip">看不清？点击验证码图片刷新</small>
        </div>
        <p v-if="error" class="state-error">{{ error }}</p>
        <button type="submit" class="btn btn-primary" :disabled="loading">
          {{ loading ? '登录中…' : '登录' }}
        </button>
      </form>

      <form v-else class="login-form" @submit.prevent="submitEmail">
        <div class="field">
          <span>管理员邮箱</span>
          <div class="email-row">
            <input v-model="emailPrefix" type="text" placeholder="邮箱账号" autocomplete="email" />
            <select v-model="emailSuffix" class="email-suffix">
              <option v-for="s in suffixOptions" :key="s" :value="s">{{ s }}</option>
            </select>
          </div>
        </div>
        <div class="field">
          <span>邮件验证码</span>
          <div class="email-code-row">
            <input v-model="emailCode" type="text" maxlength="6" placeholder="6 位验证码" autocomplete="one-time-code" />
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              :disabled="countdown > 0 || emailSending"
              @click="requestEmailCode"
            >
              {{ emailSending ? '发送中…' : countdown > 0 ? countdown + 's 后重发' : '获取验证码' }}
            </button>
          </div>
          <small class="field-tip">获取验证码前需完成滑块安全验证</small>
        </div>
        <p v-if="error" class="state-error">{{ error }}</p>
        <button type="submit" class="btn btn-primary" :disabled="emailLoading">
          {{ emailLoading ? '验证中…' : '邮箱登录' }}
        </button>
      </form>

      <div v-if="turnstileSiteKey" id="turnstile-box" class="turnstile-box"></div>
    </div>

    <SlideCaptcha
      :show="slideShow"
      title="获取邮箱验证码 · 安全验证"
      @success="onSlideSuccess"
      @close="slideShow = false"
    />
  </div>
</template>
