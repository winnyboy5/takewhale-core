// #231: the Undo button on a success toast. A wrong Undo loses or misplaces work, so
// it acts only while nothing has moved on since the toast appeared.
import { api, toApiError } from '@/api'
import { useToast, type ToastItem } from '@/components/useToast'
import { useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'

let epoch = 0

/** A new version, a switch or a send is starting: earlier Undo offers are void. */
export function expireUndo() {
  epoch++
  useToast().dismissUndo()
}

/** The checked-out branch and its newest version; name is null when HEAD is detached. */
export async function headBranch(root: string) {
  const { current, branches } = await api.branchList(root)
  return { current, entry: branches.find((b) => !b.remote && b.name === current) }
}

/**
 * Call before the operation the offer is about. Returns the toast's Undo for `ops.track`, or
 * nothing when something moved on meanwhile. `unchanged` is asked again at click time.
 */
export function undoOffer(root: string, title: string, unchanged: () => Promise<boolean>, undo: (again: () => void) => Promise<unknown>): () => ToastItem['action'] {
  const mine = epoch
  const repo = useRepoStore()
  const ops = useOpsStore()
  const toast = useToast()
  let used = false
  const stale = () => mine !== epoch || repo.path !== root
  const busy = () => ops.running.length > 0 || ops.queued.length > 0
  const action = { label: 'Undo', undo: true, run: () => void click() }

  async function click() {
    if (used) return
    used = true
    try {
      const ok = !stale() && !busy() && (await unchanged())
      // Asked again: something may have started while the repository was being read.
      if (!stale() && busy()) toast.push({ kind: 'warning', title, description: 'Wait for the current operation to finish, then try again.', action })
      else if (!ok || stale()) toast.push({ kind: 'warning', title, description: 'Nothing was undone: the repository has changed, or this version may already have been sent.' })
      else await undo(() => void click())
    } catch (e) {
      toast.push({ kind: 'error', title, description: toApiError(e).message })
    } finally {
      used = false
    }
  }

  return () => (stale() ? undefined : action)
}
