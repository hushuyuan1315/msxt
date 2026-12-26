<script setup vapor lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, setToken, type AuthUser, type SlideResult } from '@/api'
import SlideCaptcha from '@/components/SlideCaptcha.vue'
import { notify, settings, user } from '@/composables/useSite'
import { ADMIN_ENTRY } from '@/config'

const router = useRouter()

const bindEmail = ref(user.value?.email || '')
const bindCode = ref('')
const countdown = ref(0)
const codeSending = ref(false)
const bindSaving = ref(false)
const bindError = ref('')
const slideShow = ref(false)
const turnstileToken = ref('')
const turnstileSiteKey = ref('')
const mailEnabled = ref(true)
let timer: ReturnType<typeof setInterval> | null = null

const emailDone = computed(() => Boolean(user.value?.email_bound))

onMounted(() => {
  api
    .securityStatus()
    .then((s) => {
      mailEnabled.value = s.mail_enabled
      turnstileSiteKey.value = s.turnstile_site_key
      if (s.turnstile_site_key) loadTurnstile(s.turnstile_site_key)
    })
    .catch(() => {})
})

onUnmounted(() => {
  if (timer) clearInterval(timer)
})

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

function loadTurnstile(sitekey: string) {
  const run = () => {
    const api = turnstileApi()
    if (!api) return
    turnstileWidgetId = api.render('#setup-turnstile', {
      sitekey,
      callback: (token: string) => {
        turnstileToken.value = token
      },
      'expired-callback': () => {
        turnstileToken.value = ''
        api.reset(turnstileWidgetId)
      },
      'error-callback': () => {
        bindError.value = '人机验证加载失败，请检查网络后刷新页面'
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
    bindError.value = '人机验证脚本加载失败，请确认网络可访问 challenges.cloudflare.com'
  }
  document.head.appendChild(script)
}

function applyUser(next: AuthUser, token: string) {
  setToken(token)
  user.value = next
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

function requestBindCode() {
  bindError.value = ''
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(bindEmail.value.trim())) {
    bindError.value = '请输入有效的管理员邮箱地址'
    return
  }
  if (!mailEnabled.value) {
    bindError.value = '邮件服务未配置，请联系部署者配置 SMTP'
    return
  }
  slideShow.value = true
}

async function onSlideSuccess(result: SlideResult) {
  slideShow.value = false
  codeSending.value = true
  bindError.value = ''
  try {
    await api.sendBindEmailCode({
      email: bindEmail.value.trim(),
      slide_token: result.token,
      slide_offset: result.offset,
      slide_trace: result.trace,
      turnstile_token: currentTurnstileToken(),
    })
    notify('验证码已发送，5 分钟内有效', 'success')
    startCountdown()
  } catch (e) {
    bindError.value = e instanceof Error ? e.message : '验证码发送失败'
    turnstileToken.value = ''
    try { turnstileApi()?.reset?.(turnstileWidgetId) } catch { /* ignore */ }
  } finally {
    codeSending.value = false
  }
}

async function submitBind() {
  bindError.value = ''
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(bindEmail.value.trim())) {
    bindError.value = '请输入有效的管理员邮箱地址'
    return
  }
  if (!bindCode.value.trim()) {
    bindError.value = '请输入 6 位邮件验证码'
    return
  }
  bindSaving.value = true
  try {
    const res = await api.bindEmail(bindEmail.value.trim(), bindCode.value.trim())
    bindCode.value = ''
    notify('管理员邮箱绑定成功，现已可用邮箱验证码登录', 'success')
    applyUser(res.user, res.token)
  } catch (e) {
    bindError.value = e instanceof Error ? e.message : '绑定邮箱失败'
  } finally {
    bindSaving.value = false
  }
}

function logout() {
  router.replace(ADMIN_ENTRY)
}
</script>

<template>
  <div class="login-wrap setup-wrap">
    <div class="login-card setup-card">
      <div class="login-head">
        <div class="login-brand">
          <span class="brand-mark">✦</span>
          <div class="login-brand-text">
            <h1>绑定管理员邮箱</h1>
            <p>绑定后可使用邮箱验证码登录管理后台（可选）</p>
          </div>
        </div>
        <button type="button" class="login-back" @click="logout">返回后台</button>
      </div>

      <section class="setup-block" :class="{ 'is-done': emailDone }">
        <div class="setup-block-head">
          <h2>管理员邮箱</h2>
          <span class="setup-badge" :class="{ done: emailDone }">{{ emailDone ? '已绑定' : '可选' }}</span>
        </div>
        <p class="setup-desc">
          {{ emailDone ? `已绑定 ${user?.email}，该邮箱可用于验证码登录。` : '绑定后即可使用「邮箱验证码」登录；未绑定的邮箱无法接收登录验证码。' }}
        </p>
        <div class="setup-fields">
          <label class="field">
            <span>管理员邮箱</span>
            <input v-model="bindEmail" type="email" autocomplete="email" placeholder="例如 name@163.com" />
          </label>
          <div class="email-code-row">
            <input v-model="bindCode" type="text" maxlength="6" placeholder="6 位邮件验证码" autocomplete="one-time-code" />
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              :disabled="countdown > 0 || codeSending"
              @click="requestBindCode"
            >
              {{ codeSending ? '发送中…' : countdown > 0 ? countdown + 's 后重发' : '获取验证码' }}
            </button>
          </div>
          <small class="field-tip">获取验证码前需完成滑块安全验证</small>
        </div>
        <p v-if="bindError" class="state-error">{{ bindError }}</p>
        <button type="button" class="btn btn-primary" :disabled="bindSaving" @click="submitBind">
          {{ bindSaving ? '绑定中…' : emailDone ? '更换绑定邮箱' : '绑定邮箱' }}
        </button>
      </section>

      <div id="setup-turnstile" v-if="turnstileSiteKey" class="turnstile-box"></div>
    </div>

    <SlideCaptcha
      :show="slideShow"
      title="绑定邮箱 · 安全验证"
      @success="onSlideSuccess"
      @close="slideShow = false"
    />
  </div>
</template>
