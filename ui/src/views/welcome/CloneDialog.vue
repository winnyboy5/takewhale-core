<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { api, toApiError, type ApiError } from '@/api'
import Button from '@/components/Button.vue'
import Dialog from '@/components/Dialog.vue'
import ErrorState from '@/components/ErrorState.vue'
import MoreOptions from '@/components/MoreOptions.vue'
import { refNameError } from '@/lib/inspect'
import { lateError, missingHint } from '@/lib/lateError'
import ProgressBar from '@/components/ProgressBar.vue'
import ServerPicker from '@/components/ServerPicker.vue'
import TextField from '@/components/TextField.vue'
import TransferStats from '@/components/TransferStats.vue'
import { baseName } from '@/lib/persist'
import { pickFolder, useOpenRepo } from '@/shell/useOpenRepo'
import { etaOf, rateOf, useOpsStore } from '@/stores/ops'

const open = defineModel<boolean>('open', { default: false })
const ops = useOpsStore()
const { openPath } = useOpenRepo()

const url = ref('')
const dest = ref('')
const branch = ref('')
const branchError = computed(() => (branch.value ? (refNameError(branch.value) ?? undefined) : undefined))
const error = ref<ApiError | null>(null)
const opId = ref<string | null>(null)

const op = computed(() => ops.ops.find((o) => o.id === opId.value))
const running = computed(() => op.value?.status === 'running')
// Finished bars are decided; only the ones still moving are shown.
const bars = computed(() => (op.value ? [...op.value.bars.values()].filter((b) => !b.done) : []))
const urlError = computed(() => (url.value && !/^https?:\/\/[^\s/]+/.test(url.value) && !/^([a-zA-Z]:)?[\\/]/.test(url.value) ? 'Use an http(s) address or a local folder path' : undefined))
// #225: errors wait for a pause in typing; the disabled Clone says what is missing.
const urlLate = lateError(urlError)
const branchLate = lateError(branchError)
const why = computed(() =>
  missingHint([
    [!!url.value, 'Enter the repository address or pick a server.'],
    [!urlError.value, 'Fix the repository address.'],
    [!!dest.value, 'Choose a folder to save into.'],
    [!branchError.value, 'Fix the branch name under More options.'],
  ]),
)

watch(open, (o) => {
  if (o && !running.value) {
    error.value = null
    urlLate.reset()
    branchLate.reset()
  }
})

async function browse() {
  const dir = await pickFolder('Choose where to save the clone')
  if (dir) dest.value = dir
}

async function submit() {
  urlLate.now()
  branchLate.now()
  if (running.value || !url.value || !dest.value || urlError.value || branchError.value) return
  error.value = null
  const target = dest.value
  // Fixed now: a Retry clones what was asked, not what the form says by then.
  const from = url.value
  const first = branch.value.trim() || undefined
  let id = ''
  const clone = (): Promise<unknown> =>
    ops.track(
      { kind: 'clone', bannered: true, label: `Clone ${baseName(from)}`, cancel: () => api.cancelOp(id), retry: () => { if (!running.value) void finish().catch(() => {}) } },
      (report, opIdent) => {
        id = opIdent
        opId.value = opIdent
        return api.clone(from, target, opIdent, report, first)
      },
      () => `Cloned into ${target}`,
    )
  const finish = async () => {
    await clone()
    error.value = null
    open.value = false
    await openPath(target)
  }
  try {
    await finish()
  } catch (e) {
    const err = toApiError(e)
    if (err.code !== 'cancelled') error.value = err
  }
}
</script>

<template>
  <Dialog v-model:open="open" :dismissable="!running" title="Clone repository" description="Download a repository and all its history to this computer.">
    <form v-if="!running" class="form" @submit.prevent="submit">
      <ServerPicker v-model="url" typed-label="Repository URL" :typed-error="urlLate.shown.value" />
      <div class="dest">
        <TextField v-model="dest" label="Save into" placeholder="D:\Projects\hero-film" mono />
        <Button @click="browse">Browse…</Button>
      </div>
      <MoreOptions data-testid="clone-more">
        <TextField v-model="branch" label="Branch to check out" hint="Leave empty for main." flag="--branch" placeholder="main" :error="branchLate.shown.value" mono />
      </MoreOptions>
      <ErrorState v-if="error" :code="error.code" :message="error.message" :details="error.details" @retry="submit" />
      <div class="foot">
        <p v-if="why" id="clone-why" class="why">{{ why }}</p>
        <Button @click="open = false">Cancel</Button>
        <Button type="submit" variant="primary" :disabled="!!why" :aria-describedby="why ? 'clone-why' : undefined">Clone</Button>
      </div>
    </form>

    <div v-else class="run" data-testid="clone-progress">
      <p class="phase" aria-live="polite">{{ op?.phase || 'Connecting…' }}</p>
      <ul>
        <li v-for="b in bars" :key="b.id">
          <span>{{ b.msg }}</span>
          <ProgressBar :label="b.msg || 'Clone'" :value="b.len != null ? b.pos : null" :max="b.len ?? 100" />
          <TransferStats v-if="b.unit === 'bytes'" :done="b.pos" :total="b.len" :rate="rateOf(b)" :eta="etaOf(b)" />
        </li>
      </ul>
      <ProgressBar v-if="!bars.length" label="Clone" :value="null" />
      <div class="foot">
        <Button variant="secondary" @click="ops.cancel(op!.id)">Cancel clone</Button>
      </div>
    </div>
  </Dialog>
</template>

<style scoped>
.form,
.run {
  display: grid;
  gap: var(--space-4);
}
.dest {
  display: grid;
  grid-template-columns: 1fr auto;
  align-items: end;
  gap: var(--space-3);
}
.foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-3);
}
.phase {
  margin: 0;
  font-weight: 500;
}
ul {
  display: grid;
  gap: var(--space-4);
  margin: 0;
  padding: 0;
  list-style: none;
}
li {
  display: grid;
  gap: var(--space-1);
}
.why {
  margin: 0 auto 0 0;
  color: var(--text-muted);
  font-size: var(--fs-sm);
}
</style>
