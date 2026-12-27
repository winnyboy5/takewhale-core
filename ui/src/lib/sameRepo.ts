import { toApiError } from '@/api'
import { useToast } from '@/components/useToast'
import { useRepoStore } from '@/stores/repo'

/** False once another project is open: a late result of `root` must then be dropped. */
export const stillOpen = (root: string): boolean => useRepoStore().path === root

/** A failure of a project that is no longer open has no banner to land in: say it here. */
export function lateError(label: string, root: string, e: unknown): void {
  const err = toApiError(e)
  if (err.code !== 'cancelled') useToast().push({ kind: 'error', title: label, description: `${err.message} (in ${root})` })
}

/** A Retry for something started in `root`: with another repository or branch open it only says so. */
export function sameRepo(root: string, retry: () => void): () => void {
  const repo = useRepoStore()
  const toast = useToast()
  const branch = repo.status?.branch?.name
  return () => {
    if (repo.path === root && (!branch || repo.status?.branch?.name === branch)) retry()
    else toast.push({ kind: 'warning', title: 'Nothing was done', description: `That was started in ${root}${branch ? ` on branch ${branch}` : ''}. Open it there again to retry.` })
  }
}
