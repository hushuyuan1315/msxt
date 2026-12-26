<script setup vapor lang="ts">
import { computed } from 'vue'
import { settings } from '@/composables/useSite'

const customImage = computed(() => settings.value.hero_badge_image.trim())
</script>

<template>
  <div class="mt-brand-wrap">
    <div class="mt-brand-card">
      <div class="mt-brand-art" aria-hidden="true">
        <svg viewBox="0 0 280 210" class="mt-brand-orbit" fill="none">
          <defs>
            <pattern id="mt-dot-grid" width="18" height="18" patternUnits="userSpaceOnUse">
              <circle cx="1.5" cy="1.5" r="1" class="mt-grid-dot" />
            </pattern>
            <linearGradient id="mt-orbit-grad" x1="20" y1="180" x2="250" y2="30" gradientUnits="userSpaceOnUse">
              <stop offset="0%" stop-color="rgb(var(--theme-rgb))" stop-opacity=".15" />
              <stop offset="55%" stop-color="rgb(var(--theme-rgb))" stop-opacity=".85" />
              <stop offset="100%" stop-color="rgb(var(--theme-rgb))" stop-opacity=".2" />
            </linearGradient>
          </defs>
          <rect width="280" height="210" fill="url(#mt-dot-grid)" />
          <g transform="translate(140 105) rotate(-24)">
            <ellipse rx="104" ry="46" stroke="url(#mt-orbit-grad)" stroke-width="1.6" />
            <ellipse rx="72" ry="72" stroke="rgb(var(--theme-rgb))" stroke-opacity=".28" stroke-width="1" stroke-dasharray="3 6" />
            <path d="M -104 0 A 104 46 0 0 1 62 -37" stroke="rgb(var(--theme-rgb))" stroke-width="2.4" stroke-linecap="round" />
            <circle cx="62" cy="-37" r="5.5" fill="rgb(var(--theme-rgb))" />
            <circle cx="62" cy="-37" r="11" fill="rgb(var(--theme-rgb))" fill-opacity=".14" />
            <circle cx="-104" cy="0" r="3.5" class="mt-node-soft" />
          </g>
          <g class="mt-spark">
            <path d="M 224 44 L 224 56 M 218 50 L 230 50" stroke="rgb(var(--theme-rgb))" stroke-width="1.5" stroke-linecap="round" />
            <path d="M 56 152 L 56 160 M 52 156 L 60 156" stroke="rgb(var(--theme-rgb))" stroke-opacity=".55" stroke-width="1.2" stroke-linecap="round" />
            <circle cx="198" cy="164" r="2.2" fill="rgb(var(--theme-rgb))" fill-opacity=".6" />
          </g>
        </svg>
        <span class="mt-brand-coord">ORBIT · 01</span>
      </div>

      <img v-if="customImage" :src="customImage" alt="品牌图" class="mt-brand-image" />

      <div v-else class="mt-brand-caption">
        <div class="mt-brand-rule"><span /></div>
        <div class="mt-brand-title">
          <span>{{ settings.hero_badge_line1 }}</span>
          <span>{{ settings.hero_badge_line2 }}</span>
        </div>
        <div class="mt-brand-en">{{ settings.hero_badge_en }}</div>
      </div>
    </div>
  </div>
</template>
