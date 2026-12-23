import { defineStore } from 'pinia'
import { computed, ref, shallowRef, watch } from 'vue'
import { api, toApiError, type ApiError, type BranchCreateOpts, type BranchDeleteOpts, type BranchEntryReport, type BranchSwitchOpts, type Progress } from '@/api'
import type { ToastItem } from '@/components/useToast'
import { expireUndo, headBranch, undoOffer } from '@/lib/undoOffer'
import { useHistoryStore } from './history'
import { useOpsStore } from './ops'
import { useRepoStore } from './repo'
import { lateError, sameRepo, stillOpen } from '@/lib/sameRepo'

/** Branches view state: list plus create / switch / rename / delete. */
export const useBranchesStore = defineStore('branches', () => {
  const repo = useRepoStore()
  const history = useHistoryStore()
  const ops = useOpsStore()

  const list = shallowRef<BranchEntryReport[]>([])
  /** Remote-tracking branches (`origin/feature`): what the last fetch saw. */
  const remotes = shallowRef<BranchEntryReport[]>([])
  const current = ref<string | null>(null)
  const loaded = ref(false)
  const loading = ref(false)
  const error = ref<ApiError | null>(null)
  /** The last failed action (e.g. a dirty working tree refusing a switch). */
  const actionError = ref<ApiError | null>(null)
  const busy = ref(false)
  const switchOpId = ref<string | null>(null)
  let token = 0

  /** The switch in flight, for the progress overlay. */
  const switching = computed(() => ops.ops.find((o) => o.id === switchOpId.value && o.status === 'running'))

  async function refresh() {
    if (!repo.path) return
    const mine = ++token
    loading.value = true
    error.value = null
    try {
      const r = await api.branchList(repo.path)
      if (mine !== token) return
      list.value = r.branches.filter((b) => !b.remote)
      current.value = r.current
      loaded.value = true
      // Remote-tracking branches are a bonus: a failure here must not hide the local list.
      const rr = await api.branchList(repo.path, true).catch(() => null)
      if (mine === token) remotes.value = rr ? rr.branches.filter((b) => b.remote) : []
    } catch (e) {
      if (mine === token) error.value = toApiError(e)
    } finally {
      if (mine === token) loading.value = false
    }
  }

  /** #231: repeats the action that failed (set only on failure), for the error banner's Retry. */
  const retry = ref<(() => void) | undefined>()
  async function act(
    label: string,
    run: (root: string, report: (p: Progress) => void) => Promise<unknown>,
    done: string,
    isSwitch = false,
    /** `action`: the success toast's Undo. `again`: this is the Undo itself, and this repeats it. */
    undo: { action?: () => ToastItem['action']; again?: () => void } = {},
    /**
     * Offer Retry: only when repeating it later without a question can overwrite or remove nothing.
     * A function is what Retry repeats, for a caller that has more to do afterwards.
     */
    safe: boolean | (() => unknown) = false,
  ) {
    if (!repo.path || busy.value) return false
    const root = repo.path
    busy.value = true
    actionError.value = null
    // The Undo's own repeat checks again that nothing has moved on.
    const again = undo.again ?? (safe ? sameRepo(root, typeof safe === 'function' ? () => void safe() : () => void act(label, run, done, isSwitch, undo, safe)) : undefined)
    try {
      // A failed Undo gets the error toast too: the person may not be on this page.
      await ops.track({ kind: 'other', label, bannered: !undo.again, retry: again, action: undo.action }, (report, id) => {
        if (isSwitch) switchOpId.value = id
        return run(root, report)
      }, () => done)
      return true
    } catch (e) {
      if (!stillOpen(root)) {
        // A failed Undo is not bannered: it raised its own toast.
        if (!undo.again) lateError(label, root, e)
        return false
      }
      actionError.value = toApiError(e)
      retry.value = again
      return false
    } finally {
      busy.value = false
      switchOpId.value = null
      await Promise.all([refresh(), repo.refresh(), history.loaded ? history.refreshRefs() : undefined])
    }
  }

  /** `again`: what Retry repeats when the caller goes on after creating. */
  const create = (name: string, opts?: BranchCreateOpts, again?: () => unknown) =>
    act(`Create branch ${name}`, (root) => api.branchCreate(root, name, opts), `Created branch ${name}`, false, {}, again ?? true)
  /** Switch, and offer to switch back: not from a detached HEAD, nor after unsaved changes were thrown away. */
  function switchTo(name: string, opts?: BranchSwitchOpts, safe = true) {
    const root = repo.path
    const label = `Switch to ${name}`
    const run = (r: string, report: (p: Progress) => void) => api.branchSwitch(r, name, report, opts)
    if (!root || busy.value) return Promise.resolve(false)
    expireUndo()
    if (opts?.force) return act(label, run, `Switched to ${name}`, true)

    /** The checked-out branch with its newest version, or undefined (detached, no versions, unreadable). */
    const at = () =>
      headBranch(root).then(
        (h) => (h.entry?.oid ? { name: h.entry.name, oid: h.entry.oid } : undefined),
        () => undefined,
      )
    let from: Awaited<ReturnType<typeof at>>
    let to: Awaited<ReturnType<typeof at>>
    const offer = undoOffer(
      root,
      `Undo ${label}`,
      async () => {
        const now = await at()
        return now?.name === to!.name && now.oid === to!.oid
      },
      (again) => act(`Switch to ${from!.name}`, (r, report) => api.branchSwitch(r, from!.name, report), `Switched to ${from!.name}`, true, { again }),
    )
    return act(
      label,
      async (r, report) => {
        from = await at()
        await run(r, report)
        to = await at()
      },
      `Switched to ${name}`,
      true,
      { action: () => (from && to && from.name !== to.name ? offer() : undefined) },
      safe,
    )
  }
  /** Make a local branch that follows a remote-tracking one (`origin/feature`) and switch to it. */
  const checkoutRemote = (remoteName: string) => switchTo(remoteName, { create: true, track: true })
  const remove = (name: string, opts?: BranchDeleteOpts) =>
    act(`Delete branch ${name}`, (root) => api.branchDelete(root, name, opts), `Deleted branch ${name}`)
  /** Forget a remote-tracking branch on this computer; nothing changes on the server. */
  const forgetRemote = (name: string) => remove(name, { remote: true })
  const rename = (from: string, to: string, overwrite = false) =>
    act(`Rename ${from}`, (root) => api.branchRename(root, from, to, overwrite), `Renamed ${from} to ${to}`)
  const protect = (name: string) =>
    act(`Protect ${name}`, (root) => api.branchProtect(root, name, false), `Protected ${name}`)
  const unprotect = (name: string) => act(`Remove protection from ${name}`, (root) => api.branchProtect(root, name, true), `${name} is no longer protected`)

  /** One branch's details (`branch show`). */
  const detail = shallowRef<BranchEntryReport | null>(null)
  async function show(name: string) {
    if (!repo.path) return
    detail.value = null
    actionError.value = null
    const root = repo.path
    try {
      const d = await api.branchShow(root, name)
      if (stillOpen(root)) detail.value = d
    } catch (e) {
      if (!stillOpen(root)) return lateError(`Read branch ${name}`, root, e)
      actionError.value = toApiError(e)
      retry.value = () => void show(name)
    }
  }

  watch(
    () => repo.path,
    () => {
      token++
      list.value = []
      remotes.value = []
      detail.value = null
      current.value = null
      loaded.value = false
      error.value = null
      actionError.value = null
    },
  )

  return { list, remotes, current, loaded, loading, error, actionError, busy, switching, detail, retry, refresh, create, switchTo, checkoutRemote, remove, forgetRemote, rename, protect, unprotect, show }
})
