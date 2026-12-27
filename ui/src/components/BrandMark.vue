<script setup lang="ts">
import dark from '@/assets/logo.svg'
import light from '@/assets/logo-light.svg'
import dark16 from '@/assets/logo-16.svg'
import light16 from '@/assets/logo-16-light.svg'

withDefaults(defineProps<{ size?: number; small?: boolean }>(), { size: 32, small: false })
</script>

<template>
  <span class="mark">
    <img class="on-light" :src="small ? light16 : light" alt="" :width="size" :height="size" />
    <img class="on-dark" :src="small ? dark16 : dark" alt="" :width="size" :height="size" />
  </span>
</template>

<style scoped>
.mark {
  display: inline-flex;
}
img {
  display: block;
}
.on-dark {
  display: none;
}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme='light']) .on-light {
    display: none;
  }
  :root:not([data-theme='light']) .on-dark {
    display: block;
  }
}
:root[data-theme='dark'] .on-light {
  display: none;
}
:root[data-theme='dark'] .on-dark {
  display: block;
}
</style>
