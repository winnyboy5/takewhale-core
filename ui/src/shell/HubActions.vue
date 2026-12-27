<script setup lang="ts">
// Get latest / Send: part of the daily loop, so they sit in every work hub's header.
import { computed, onMounted, ref, useId, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ArrowDown, ArrowUp } from 'lucide-vue-next'
import Button from '@/components/Button.vue'
import ServerChip from './ServerChip.vue'
import { BAR_DELAY_MS } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useServerStore } from '@/stores/server'
import { useSyncStore } from '@/stores/sync'

const repo = useRepoStore()
const sync = useSyncStore()
const router = useRouter()
const route = useRoute()

onMounted(() => {
  if (repo.path && !sync.loaded) void sync.refresh()
})
watch(
  () => repo.path,
  (p) => p && void sync.refresh(),
)

const up = computed(() => repo.status?.branch.upstream)
const behind = computed(() => up.value?.behind ?? 0)
const ahead = computed(() => up.value?.ahead ?? 0)
// A branch that is not on the server yet is published: the first send also makes it follow the remote.
const unpublished = computed(() => !!repo.status?.branch.name && !repo.status.branch.detached && !up.value)

// #221: an off button says why and stays in the tab order (aria-disabled, not
// disabled), so keyboard and screen-reader users reach the reason too. Each
// reason is [described in full, short visible hint], in the order a person would
// fix it. A server prompt or start happens inside the preflight, so it is named first.
type Why = [full: string, hint: string]
const same = (s: string): Why => [s, s]
const server = useServerStore()
// A quick check of the remote would only flash its hint; the description and click guard do not wait.
const slowCheck = ref(false)
watch(
  () => sync.preflighting,
  (on, _was, onCleanup) => {
    slowCheck.value = false
    if (!on) return
    const t = setTimeout(() => (slowCheck.value = true), BAR_DELAY_MS)
    onCleanup(() => clearTimeout(t))
  },
  { immediate: true },
)
const offWhy = computed((): Why | null => {
  if (!repo.path) return ['Open a repository first.', 'Open a repository first']
  // No list yet is not "no remote". Loading is over too soon for a visible hint.
  if (!sync.loaded) return sync.error ? same('Could not read the remotes') : ['Reading the remotes…', '']
  if (!sync.remote) return ['Add a remote first: use Publish… next to these buttons.', 'Add a remote first']
  // A running transfer already shows in the activity pill: no visible hint.
  if (sync.active) return ['Busy: wait for the current step to finish.', '']
  if (sync.editing) return same('Changing the remote…')
  if (server.startPrompt) return same('Waiting for the server')
  if (server.starting) return same('Server is starting')
  if (sync.preflighting) return ['Checking the remote…', slowCheck.value ? 'Checking the remote…' : '']
  return null
})
const sendOff = computed(
  (): Why | null =>
    offWhy.value ??
    (sync.pushDeleteNeedsName ? ['Name the branch to delete on the Sync page first.', 'Name branches to delete'] : null),
)
const pullWhy = computed(() => offWhy.value?.[0] ?? '')
const sendWhy = computed(() => sendOff.value?.[0] ?? '')
const hint = computed(() => sendOff.value?.[1] ?? '')
const pullWhyId = useId()
const sendWhyId = useId()

function pull() {
  if (!pullWhy.value) void sync.run('pull')
}

function send() {
  if (sendWhy.value) return
  // Overwriting or deleting on the remote is confirmed on the Sync page, where its options are.
  if (!sync.pushNeedsConfirm) return void (unpublished.value ? sync.publish() : sync.run('push'))
  sync.confirmPushOpen = true
  if (route.path !== '/branches/sync') void router.push('/branches/sync')
}
</script>

<template>
  <div class="acts">
    <ServerChip />
    <div class="btns" role="group" aria-label="Share work">
    <Button
      :aria-disabled="pullWhy ? 'true' : undefined"
      :aria-describedby="pullWhy ? pullWhyId : undefined"
      :title="pullWhy || undefined"
      :variant="behind > 0 && ahead === 0 ? 'primary' : 'secondary'"
      @click="pull"
    >
      <ArrowDown :size="16" aria-hidden="true" /> Get latest<span v-if="behind" class="n"> {{ behind }}</span>
    </Button>
    <Button
      :aria-disabled="sendWhy ? 'true' : undefined"
      :aria-describedby="sendWhy ? sendWhyId : undefined"
      :title="sendWhy || undefined"
      :variant="ahead > 0 ? 'primary' : 'secondary'"
      @click="send"
    >
      <ArrowUp :size="16" aria-hidden="true" /> {{ unpublished ? 'Publish branch' : 'Send' }}<span v-if="ahead" class="n"> {{ ahead }}</span>
    </Button>
    <span v-if="hint" class="why" aria-hidden="true">{{ hint }}</span>
    <span :id="pullWhyId" class="sr-only">{{ pullWhy }}</span>
    <span :id="sendWhyId" class="sr-only">{{ sendWhy }}</span>
    </div>
  </div>
</template>

<style scoped>
.btns {
  position: relative;
  display: grid;
  flex: none;
  grid-template-columns: auto auto;
  column-gap: var(--space-2);
}
/* No box of its own: the chip and the buttons are the header's own items, so only the chip gives way
   (see .chipwrap) and the buttons never shrink out of the window. */
.acts {
  display: contents;
}
.n {
  font-weight: 600;
}
/* Under the buttons and out of the flow: it takes no width from the chip and the tabs, and the
   buttons never move. Small enough for the 13px between a button and the header's border. */
.why {
  position: absolute;
  top: 100%;
  right: 0;
  color: var(--text-muted);
  font-size: var(--fs-xs);
  line-height: 13px;
  white-space: nowrap;
}
</style>
