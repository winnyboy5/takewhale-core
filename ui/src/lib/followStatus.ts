import { watch, type Ref } from 'vue'
import type { StatusReport } from '@/api'
import type { OperationKind } from '@/api/generated/OperationKind'
import { useRepoStore } from '@/stores/repo'

/**
 * Follows one kind of stopped operation in the status. `found`: the status reports it (also after a
 * restart). `gone`: it was reported and no longer is, so it was finished elsewhere (a terminal).
 * Never while the store's own action runs: that applies its own result.
 */
export function followStatus(kind: OperationKind, busy: Ref<boolean>, found: (s: StatusReport) => void, gone: () => void): void {
  const repo = useRepoStore()
  let seen = false
  watch(() => repo.path, () => void (seen = false))
  watch(
    () => repo.status,
    (s) => {
      if (!s) return
      if (s.operation?.kind === kind) {
        seen = true
        if (!busy.value) found(s)
      // A report without the field (an older program) says nothing either way.
      } else if (seen && s.operation !== undefined && !busy.value) {
        seen = false
        gone()
      }
    },
    { immediate: true },
  )
}

/**
 * The status is the newer word on what is still undecided: a file it no longer lists was decided,
 * one it lists is not, also when the list here never had it.
 */
export function mergeUnresolved<T extends { path: string; resolved: unknown }>(list: T[], unresolved: string[], add: (path: string) => T): T[] {
  const left = new Set(unresolved)
  const known = new Set(list.map((c) => c.path))
  return [
    ...list.map((c) => ({ ...c, resolved: left.has(c.path) ? null : (c.resolved ?? 'staged') })),
    ...unresolved.filter((path) => !known.has(path)).map(add),
  ]
}
