import { computed, ref } from 'vue'
import { toApiError, type ApiError, type Progress } from '@/api'
import { useToast } from '@/components/useToast'
import { useOpsStore, type Warn } from './ops'
import { useRepoStore } from './repo'
import { lateError, sameRepo, stillOpen } from '@/lib/sameRepo'

/**
 * One write at a time for a view's store: a busy flag, the last failure, and the running
 * op (for its progress bar). `run` resolves to the result, or null when it failed (the
 * error is in `error`). `after` refreshes the view's own data; the repo status always refreshes.
 */
export function useAction(after: () => Promise<unknown>) {
  const repo = useRepoStore()
  const ops = useOpsStore()
  const toast = useToast()
  const busy = ref(false)
  const error = ref<ApiError | null>(null)
  const opId = ref<string | null>(null)
  /** What Retry runs for the last failure, for the view's banner; unset when the action may not be repeated. */
  const retry = ref<(() => void) | undefined>()
  const running = computed(() => ops.ops.find((o) => o.id === opId.value && o.status === 'running'))

  async function run<T>(
    label: string,
    fn: (root: string, report: (p: Progress) => void) => Promise<T>,
    summarize: (r: T) => string | undefined,
    warn?: (r: T) => Warn,
    /**
     * Offer Retry. Only for an action that cannot overwrite or remove anything when repeated later
     * without a question, carries no secret, and acts only on values fixed now. A function is what
     * Retry repeats: give the caller's own when it does something with the result.
     */
    safe: boolean | (() => unknown) = false,
    /** The view shows the result itself: no toast. */
    quiet = false,
    /** A small step (one file decided): do not wait for the status, so the next one can start. */
    background = false,
  ): Promise<{ value: T } | null> {
    if (busy.value) {
      const title = 'Still working on the last action'
      if (!toast.items.value.some((t) => t.title === title)) toast.push({ kind: 'info', title })
      return null
    }
    if (!repo.path) return null
    const root = repo.path
    busy.value = true
    error.value = null
    retry.value = undefined
    const again = safe ? sameRepo(root, typeof safe === 'function' ? () => void safe() : () => void run(label, fn, summarize, warn, safe, quiet, background)) : undefined
    let result: { value: T } | null = null
    let failed: { e: unknown } | undefined
    try {
      const value = await ops.track(
        { kind: 'other', label, retry: again, quiet, bannered: true },
        (report, id) => {
          opId.value = id
          return fn(root, report)
        },
        summarize,
        warn,
      )
      result = { value }
    } catch (e) {
      failed = { e }
      if (stillOpen(root)) {
        error.value = toApiError(e)
        retry.value = again
      }
    } finally {
      opId.value = null
      // Still busy: the status read here is this action's own, and the caller applies the result next.
      const read = Promise.all([after(), repo.refresh()])
      try {
        if (!(background && result)) await read
      } finally {
        busy.value = false
      }
    }
    // No result to apply, or one that will be dropped: that read was ignored as our own, so read again.
    if (!result || !stillOpen(root)) await repo.refresh()
    // Asked after the refresh: the project can be switched during it too.
    if (stillOpen(root)) return result
    if (failed) lateError(label, root, failed.e)
    return null
  }

  return { busy, error, running, retry, run }
}
