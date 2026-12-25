import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import { api, toApiError, type RestoreFailure, type RestoreReport } from '@/api'
import { followStatus } from '@/lib/followStatus'
import { shortOid } from '@/lib/history'
import { headBranch } from '@/lib/undoOffer'
import { useAction } from './action'
import { batchPaths } from './changes'
import { useHistoryStore } from './history'
import { useRepoStore } from './repo'
import { lateError, sameRepo, stillOpen } from '@/lib/sameRepo'
import { firstNames } from '@/components/format'

export type Pending =
  | { kind: 'reset'; mode: 'soft' | 'mixed' | 'hard'; rev: string }
  | { kind: 'revert'; rev: string; summary: string; also?: string[]; noCommit?: boolean; message?: string }
  | { kind: 'restore'; rev: string; path: string }
  /** Changes view: throw away unsaved changes to these files; `isNew` ones are deleted. */
  | { kind: 'discard'; files: DiscardFile[] }

export interface DiscardFile {
  path: string
  size: number | null
  /** Never saved in any version: discarding deletes it. */
  isNew: boolean
}

/**
 * Undo actions on versions and files. `ask` opens the matching confirm dialog;
 * `confirm` runs it. Nothing here runs without going through a dialog.
 */
export const useUndoStore = defineStore('undo', () => {
  const history = useHistoryStore()
  const { busy, error, running, run } = useAction(() => history.reload())

  /** What the open dialog is about; kept until the next `ask` so a confirm click can still read it. */
  const pending = ref<Pending | null>(null)
  const open = ref(false)
  /** A revert that stopped on clashes: its files, until continued or abandoned. */
  const revertConflicts = ref<string[]>([])
  /** Files the last discard could not touch (for example, open in another program). */
  const discardFailed = ref<RestoreFailure[]>([])

  /** The repository, branch and newest version, to tell whether a reset still means what the dialog said. */
  async function headNow(root = useRepoStore().path!) {
    const [head, log] = await Promise.all([headBranch(root), api.log(root, 0, 1, false)])
    return `${root}\n${head.current}\n${log.commits[0]?.oid}`
  }
  /** `headNow` as the open reset dialog was asked for; null when it could not be read. */
  let seen: Promise<string | null> | undefined

  function ask(p: Pending) {
    error.value = null
    // "Discard" (rev HEAD) throws away unsaved files and moves no branch.
    seen = p.kind === 'reset' && p.rev !== 'HEAD' ? headNow().catch(() => null) : undefined
    pending.value = p
    open.value = true
  }

  /** Repeats the failed undo or continue, for the button that fixes the error (such as the missing author). */
  const retry = ref<(() => void) | undefined>()

  async function confirm() {
    const p = pending.value
    if (!p) return false
    // Every one of these was asked in a dialog, so trying again asks again.
    retry.value = sameRepo(useRepoStore().path ?? '', () => ask(p))
    open.value = false
    if (p.kind === 'reset') {
      const { mode } = p
      const was = seen
      // Checked inside the run: it is busy meanwhile and the checked repository is the one reset.
      // ponytail: the CLI reset takes no expected HEAD, so a command-line commit between this check and the
      // reset can still move the wrong tip (recoverable from the reflog).
      const check = async (root: string) => {
        if (!was) return
        const now = await headNow(root).catch(() => undefined)
        if ((await was) !== now || useRepoStore().path !== root) {
          throw { code: 'error', message: 'Nothing was changed: the current branch or its latest version has changed, or could not be read.' }
        }
      }
      if (mode === 'hard') {
        // HEAD is git jargon: the Changes view's "Discard" goes back to the latest version.
        const latest = p.rev === 'HEAD'
        const r = await run(
          latest ? 'Discard unsaved changes' : `Go back to ${shortOid(p.rev)} and replace files`,
          async (root, report) => (await check(root), api.resetHard(root, p.rev, true, report)),
          () => (latest ? 'Discarded unsaved changes. Files match the latest version.' : 'Files now match that version'),
        )
        return !!r
      }
      const r = await run(`Move branch back to ${shortOid(p.rev)}`, async (root) => (await check(root), api.reset(root, p.rev, mode)), () => 'Branch moved; your files were not touched')
      return !!r
    }
    if (p.kind === 'revert') {
      const revs = [p.rev, ...(p.also ?? [])]
      const opts = { noCommit: p.noCommit || undefined, message: p.message?.trim() || undefined }
      const r = await run(
        revs.length > 1 ? `Undo ${revs.length} versions` : `Undo ${shortOid(p.rev)}`,
        (root) => api.revert(root, revs, opts),
        (x) => (x.status === 'conflict' ? `Stopped: ${x.conflicts.length} files clash` : x.status === 'not_committed' ? 'Undone, not saved yet' : 'Undone with a new version'),
        (x) => x.status === 'conflict' && 'decide',
      )
      if (r) revertConflicts.value = r.value.status === 'conflict' ? r.value.conflicts : []
      return !!r
    }
    if (p.kind === 'discard') {
      const paths = p.files.map((f) => f.path)
      // Two calls: --delete-new only ever covers the files the dialog listed
      // as new, so a file it called "changed" is refused by the CLI rather
      // than deleted if its status was stale.
      const changed = p.files.filter((f) => !f.isNew).map((f) => f.path)
      const fresh = p.files.filter((f) => f.isNew).map((f) => f.path)
      const both = async (root: string) => {
        const done: RestoreReport[] = []
        const calls = [
          ...batchPaths(changed).map((batch) => ({ batch, deleteNew: false })),
          ...batchPaths(fresh).map((batch) => ({ batch, deleteNew: true })),
        ]
        const failed: RestoreFailure[] = []
        for (const [i, c] of calls.entries()) {
          try {
            done.push(await api.restore(root, c.batch, c.deleteNew))
          } catch (e) {
            // Earlier batches already discarded their files: report that, not just the error.
            if (!i) throw e
            const message = toApiError(e).message
            failed.push(...calls.slice(i).flatMap((rest) => rest.batch.map((path) => ({ path, message }))))
            break
          }
        }
        return {
          restored: done.flatMap((x) => x.restored),
          deleted: done.flatMap((x) => x.deleted),
          failed: [...done.flatMap((x) => x.failed), ...failed],
        }
      }
      const label = paths.length === 1 ? `Discard ${paths[0]}` : `Discard ${paths.length} files`
      const root = useRepoStore().path ?? ''
      let left: RestoreFailure[] = []
      const r = await run(
        label,
        async (at) => {
          const done = await both(at)
          left = done.failed
          return done
        },
        (x) => (x.failed.length ? `${x.failed.length} of ${paths.length} could not be discarded` : `Discarded ${paths.length === 1 ? paths[0] : `${paths.length} files`}`),
        (x) => x.failed.length > 0,
      )
      discardFailed.value = r?.value.failed ?? []
      // The banner belongs to the project now open, so name the other one and the files here.
      if (!stillOpen(root) && left.length) {
        lateError(label, root, { code: 'error', message: `${left.length} of ${paths.length} could not be discarded: ${firstNames(left.map((f) => f.path))}` })
      }
      return !!r
    }
    const r = await run(`Restore ${p.path}`, (root) => api.restoreFile(root, p.rev, p.path), () => `Restored from ${shortOid(p.rev)}`)
    return !!r
  }

  async function revertControl(action: 'continue' | 'abort' | 'skip'): Promise<boolean> {
    retry.value = action !== 'continue' ? undefined : sameRepo(useRepoStore().path ?? '', () => void revertControl(action))
    const r = await run(
      action === 'abort' ? 'Abandon undo' : action === 'skip' ? 'Skip this version' : 'Continue undo',
      (root) => api.revertControl(root, action),
      (x) => (x.status === 'conflict' ? 'Still stopped' : 'Done'),
      (x) => x.status === 'conflict' && 'decide',
      action === 'continue' && (() => revertControl(action)),
    )
    if (r) revertConflicts.value = r.value.status === 'conflict' ? r.value.conflicts : []
    return !!r
  }

  /** Also true with every file decided: the undo still has to be continued or abandoned. */
  const revertStopped = computed(() => revertConflicts.value.length > 0 || useRepoStore().status?.operation?.kind === 'revert')

  watch(
    () => useRepoStore().path,
    () => {
      open.value = false
      pending.value = null
      error.value = null
      retry.value = undefined
      revertConflicts.value = []
      discardFailed.value = []
    },
  )
  // Found stopped, for example after a restart: the status names the files.
  followStatus(
    'revert',
    busy,
    // The status is the newer word on what still clashes, also after a step in a terminal.
    (s) => {
      if (s.unresolved) revertConflicts.value = s.unresolved
    },
    () => (revertConflicts.value = []),
  )

  return { revertStopped, pending, open, busy, error, running, retry, revertConflicts, discardFailed, ask, confirm, revertControl }
})
