<script setup lang="ts">
// #222: every keyboard shortcut, from the same list the key handler uses.
import Kbd from '@/components/Kbd.vue'
import { SHORTCUTS } from '@/shell/hubs'
</script>

<template>
  <section class="card" aria-labelledby="keys-h" data-testid="shortcuts">
    <h2 id="keys-h">Keyboard shortcuts</h2>
    <dl class="keys">
      <template v-for="s in SHORTCUTS" :key="s.keys">
        <dt><Kbd v-for="(k, i) in s.keys.split('+')" :key="i">{{ k }}</Kbd></dt>
        <dd>{{ s.action }}</dd>
      </template>
    </dl>
  </section>
</template>

<style scoped>
.keys {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: var(--space-2) var(--space-4);
  align-items: center;
  margin: 0;
}
dt {
  display: flex;
  gap: var(--space-1);
}
dd {
  margin: 0;
}
</style>
