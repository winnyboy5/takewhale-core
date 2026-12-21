<script setup lang="ts">
// Get latest / Send: part of the daily loop, so they sit in every work hub's header.
import { computed, onMounted, useId, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ArrowDown, ArrowUp } from 'lucide-vue-next'
import Button from '@/components/Button.vue'
import ServerChip from './ServerChip.vue'
import { useRepoStore } from '@/stores/repo'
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
// disabled), so keyboard and screen-reader users reach the reason too.
const offWhy = computed(() => {
  if (!repo.path) return 'Open a repository first.'
  if (!sync.remote) return 'Add a server first: use Publish… next to these buttons.'
  if (sync.busy) return 'Busy: wait for the current step to finish.'
  return ''
})
const pullWhy = computed(() => offWhy.value)
const sendWhy = computed(
  () => offWhy.value || (sync.pushDeleteNeedsName ? 'Name the branch to delete on the Sync page first.' : ''),
)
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
    <span :id="pullWhyId" class="sr-only">{{ pullWhy }}</span>
    <span :id="sendWhyId" class="sr-only">{{ sendWhy }}</span>
    </div>
  </div>
</template>

<style scoped>
.btns {
  display: flex;
  flex: none;
  gap: var(--space-2);
}
/* No box of its own: the chip and the buttons are the header's own items, so only the chip gives way
   (see .chipwrap) and the buttons never shrink out of the window. */
.acts {
  display: contents;
}
.n {
  font-weight: 600;
}
</style>
