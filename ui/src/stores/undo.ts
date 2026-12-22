import { defineStore } from 'pinia'
import { ref } from 'vue'
import { api, toApiError, type RestoreFailure, type RestoreReport } from '@/api'
import { shortOid } from '@/lib/history'
import { headBranch } from '@/lib/undoOffer'
import { useAction } from './action'
import { useHistoryStore } from './history'
import { useRepoStore } from './repo'
import { sameRepo } from '@/lib/sameRepo'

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
    // Discard, hard reset and restore overwrite files: trying again goes through the dialog.
    const destroys = p.kind === 'discard' || p.kind === 'restore' || (p.kind === 'reset' && p.mode === 'hard')
    retry.value = sameRepo(useRepoStore().path ?? '', () => {
      if (destroys) return ask(p)
      pending.value = p
      void confirm()
    })
    open.value = false
    if (p.kind === 'reset') {
      const { mode } = p
      const was = seen
      // Checked inside the run: it is busy meanwhile, the checked repository is the one reset, and the
      // activity list's Retry (soft and mixed only) checks again.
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
          undefined,
          true,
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
        (x) => x.status === 'conflict',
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
        const a = changed.length ? await api.restore(root, changed, false) : null
        let b: RestoreReport | null = null
        try {
          b = fresh.length ? await api.restore(root, fresh, true) : null
        } catch (e) {
          // The first call already discarded its files: report that, not just the error.
          if (!a) throw e
          const message = toApiError(e).message
          b = { source: a.source, restored: [], deleted: [], unstaged: [], failed: fresh.map((path) => ({ path, message })) }
        }
        const merged = [a, b].filter((x): x is RestoreReport => !!x)
        return {
          restored: merged.flatMap((x) => x.restored),
          deleted: merged.flatMap((x) => x.deleted),
          failed: merged.flatMap((x) => x.failed),
        }
      }
      const r = await run(
        paths.length === 1 ? `Discard ${paths[0]}` : `Discard ${paths.length} files`,
        both,
        (x) => (x.failed.length ? `${x.failed.length} of ${paths.length} could not be discarded` : `Discarded ${paths.length === 1 ? paths[0] : `${paths.length} files`}`),
        (x) => x.failed.length > 0,
        true,
      )
      discardFailed.value = r?.value.failed ?? []
      await useRepoStore().refresh()
      return !!r
    }
    const r = await run(`Restore ${p.path}`, (root) => api.restoreFile(root, p.rev, p.path), () => `Restored from ${shortOid(p.rev)}`, undefined, true)
    return !!r
  }

  async function revertControl(action: 'continue' | 'abort' | 'skip') {
    retry.value = action === 'abort' ? undefined : sameRepo(useRepoStore().path ?? '', () => void revertControl(action))
    const r = await run(
      action === 'abort' ? 'Abandon undo' : 'Continue undo',
      (root) => api.revertControl(root, action),
      (x) => (x.status === 'conflict' ? 'Still stopped' : 'Done'),
      (x) => x.status === 'conflict',
      action === 'abort',
    )
    if (r) revertConflicts.value = r.value.status === 'conflict' ? r.value.conflicts : []
    return !!r
  }

  return { pending, open, busy, error, running, retry, revertConflicts, discardFailed, ask, confirm, revertControl }
})
