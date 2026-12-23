<script setup lang="ts">
// "Save a version": the dock under both Files sections. Included changes become the next version.
// Only what an artist needs: what is included, a message, Save. The rest stays in `takewhale commit` (#204).
import { computed, watch } from 'vue'
import AlertDialog from '@/components/AlertDialog.vue'
import Button from '@/components/Button.vue'
import Kbd from '@/components/Kbd.vue'
import Textarea from '@/components/Textarea.vue'
import { useChangesStore } from '@/stores/changes'

const changes = useChangesStore()
// The dialog closes (and forgets the file) as it confirms, so the action is taken before that.
let pending: (() => unknown) | undefined
watch(() => changes.marked, (m) => m && (pending = m.include))
const include = () => pending?.()
const busy = computed(() => changes.busy !== null)
const canCommit = computed(() => changes.canSave && changes.message.trim().length > 0 && !busy.value)
const hint = computed(() =>
  changes.stopped ? 'Finish or cancel the step in progress first.' : !changes.canSave ? 'Include at least one change to save a version.' : !changes.message.trim() ? 'Describe what changed to save.' : '',
)
</script>

<template>
  <form class="dock" data-testid="save-dock" @submit.prevent="changes.commit()">
    <AlertDialog
      :open="!!changes.marked"
      :title="`Include ${changes.marked?.path}?`"
      description="This file still has, or may have, marked places where the two versions clash (lines starting with <<<<<<<). Only include it once they are repaired, otherwise the file is saved broken."
      confirm-label="Include anyway"
      cancel-label="Not yet"
      destructive
      @update:open="(o: boolean) => !o && (changes.marked = null)"
      @confirm="include()"
    />
    <div class="top">
      <h2>Save a version</h2>
      <p class="count" data-testid="include-count">
        {{ changes.includedCount }} of {{ changes.list.length }} {{ changes.list.length === 1 ? 'change' : 'changes' }} included
        <button v-if="changes.includedCount < changes.list.length" type="button" class="link" :disabled="busy" @click="changes.stageAll()">Include all</button>
        <button v-if="changes.includedCount" type="button" class="link" :disabled="busy" @click="changes.unstageAll()">Exclude all</button>
      </p>
    </div>
    <Textarea
      v-model="changes.message"
      label="Message"
      placeholder="What changed? For example: warmer ground texture on the dragon"
      :rows="2"
      :disabled="busy"
      @keydown.ctrl.enter.prevent="changes.commit()"
    />
    <p v-if="changes.preview" class="preview" role="status" data-testid="preview-note">{{ changes.preview }}</p>
    <div class="row">
      <p class="hint"><template v-if="hint">{{ hint }}</template><template v-else><Kbd>Ctrl</Kbd> + <Kbd>Enter</Kbd> to save</template></p>
      <Button type="submit" variant="primary" :disabled="!canCommit" :loading="changes.busy === 'commit'">Save version</Button>
    </div>
  </form>
</template>

<style scoped>
.dock {
  display: grid;
  flex: none;
  gap: var(--space-3);
  max-height: 60%;
  padding: var(--space-4) var(--space-6);
  overflow-y: auto;
  border-top: 1px solid var(--border);
  background: var(--surface);
}
.top {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: var(--space-1) var(--space-4);
}
h2 {
  margin: 0;
  font-size: var(--fs-lg);
  font-weight: 600;
}
.count {
  margin: 0;
  color: var(--text-muted);
  font-size: var(--fs-md);
}
.link {
  margin-left: var(--space-2);
  padding: 0;
  border: 0;
  border-bottom: 2px solid var(--accent);
  background: none;
  color: var(--text);
  font: 600 var(--fs-md) / 1.3 var(--font-sans);
  cursor: pointer;
}
.link:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.preview {
  margin: 0;
  padding: var(--space-2) var(--space-3);
  border-radius: var(--radius-control);
  background: var(--surface-2);
}
.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-4);
}
.hint {
  margin: 0;
  color: var(--text-muted);
  font-size: var(--fs-sm);
}
</style>
