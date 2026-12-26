<script setup vapor lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { api, setToken } from '@/api'
import PasswordInput from '@/components/PasswordInput.vue'
import { notify, user } from '@/composables/useSite'

const newPassword = ref('')
const confirmPassword = ref('')
const saving = ref(false)
const error = ref('')
let prevOverflow = ''

onMounted(() => {
  prevOverflow = document.body.style.overflow
  document.body.style.overflow = 'hidden'
})
onUnmounted(() => {
  document.body.style.overflow = prevOverflow
})

async function submit() {
  error.value = ''
  if (newPassword.value.length < 6) {
    error.value = '新密码至少需要 6 个字符'
    return
  }
  if (newPassword.value !== confirmPassword.value) {
    error.value = '两次输入的新密码不一致'
    return
  }
  saving.value = true
  try {
    const res = await api.changePassword(newPassword.value)
    setToken(res.token)
    user.value = res.user
    newPassword.value = ''
    confirmPassword.value = ''
    notify('初始密码已修改，欢迎进入管理后台', 'success')
  } catch (e) {
    error.value = e instanceof Error ? e.message : '修改密码失败，请重试'
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="force-pwd-mask" role="dialog" aria-modal="true" aria-labelledby="force-pwd-title">
    <div class="force-pwd-card">
      <div class="force-pwd-head">
        <span class="brand-mark">✦</span>
        <div>
          <h2 id="force-pwd-title">首次登录 · 请修改默认密码</h2>
          <p>当前使用的是初始密码，为保障账号安全，请设置你的新密码后继续</p>
        </div>
      </div>

      <form class="force-pwd-form" @submit.prevent="submit">
        <label class="field">
          <span>新密码（至少 6 位）</span>
          <PasswordInput
            v-model="newPassword"
            autocomplete="new-password"
            placeholder="请输入新密码"
            required
          />
        </label>
        <label class="field">
          <span>确认新密码</span>
          <PasswordInput
            v-model="confirmPassword"
            autocomplete="new-password"
            placeholder="请再次输入新密码"
            required
          />
        </label>
        <p v-if="error" class="state-error">{{ error }}</p>
        <button type="submit" class="btn btn-primary" :disabled="saving">
          {{ saving ? '保存中…' : '确认修改并进入后台' }}
        </button>
      </form>

      <p class="force-pwd-tip">修改完成后将自动进入管理后台，无需重新登录</p>
    </div>
  </div>
</template>
