import { useToast } from '@/components/useToast'
import { useRepoStore } from '@/stores/repo'

/** A Retry for something started in `root`: with another repository open it only says so. */
export function sameRepo(root: string, retry: () => void): () => void {
  const repo = useRepoStore()
  const toast = useToast()
  return () => {
    if (repo.path === root) retry()
    else toast.push({ kind: 'warning', title: 'Nothing was done', description: `That was started in ${root}. Open it again to retry it there.` })
  }
}
