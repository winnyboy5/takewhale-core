import { defineStore } from 'pinia'
import { computed, reactive, ref, shallowRef, watch } from 'vue'
import { useToast } from '@/components/useToast'
import { api, toApiError, type ApiError, type StatusReport } from '@/api'
import type { FileStatus } from '@/components/StatusBadge.vue'
import { partly } from '@/lib/errorText'
import { buildTree, flatRows, flattenTree, type FileEntry, type Row, type TreeNode } from '@/lib/fileTree'
import { load, save } from '@/lib/persist'
import { isPendingPublish, takePendingPublish } from '@/lib/servers'
import { expireUndo, headBranch, undoOffer } from '@/lib/undoOffer'
import { includeAction, mergeChanges, ProgressJoin, tickOf } from '@/lib/staging'
import { useHistoryStore } from './history'
import { useOpsStore } from './ops'
import { useRepoStore } from './repo'
import { lateError, sameRepo, stillOpen } from '@/lib/sameRepo'

export type Group = 'staged' | 'unstaged'
export type ViewMode = 'tree' | 'flat'

/** A file the inspector can describe. */
export interface SelectedFile {
  path: string
  /** Absent for a file with no change. */
  status?: FileStatus
  group?: Group
  size: number | null
}

/** Paths per `add` call, and UTF-16 units per call (separators included): well under the 32,767 Windows command-line limit. */
const ADD_BATCH = 200
const ADD_BUDGET = 24_000

/** Split paths into `add` batches capped by count and cumulative length; an oversized path gets its own batch. */
export function batchPaths(paths: string[], max = ADD_BATCH): string[][] {
  const out: string[][] = []
  let cur: string[] = []
  let size = 0
  for (const p of paths) {
    if (cur.length && (cur.length >= max || size + p.length + 1 > ADD_BUDGET)) {
      out.push(cur)
      cur = []
      size = 0
    }
    cur.push(p)
    size += p.length + 1
  }
  if (cur.length) out.push(cur)
  return out
}

/** The Changes list is one list: selection keys carry this prefix. */
const LIST = 'changes'
export const rowKey = (path: string) => `${LIST}:${path}`

function entriesOf(s: StatusReport | null): Record<Group, FileEntry[]> {
  if (!s) return { staged: [], unstaged: [] }
  // A file the engine lists as unresolved is one undecided row, whatever else the status says about
  // it: a kept binary is in no other list, and a text clash is also in `staged`.
  const undecided = new Set(s.unresolved)
  const rest = (l: FileEntry[]) => l.filter((e) => !undecided.has(e.path))
  return {
    staged: rest(s.staged.map((f) => ({ path: f.path, status: f.kind }))),
    unstaged: [
      ...[...undecided].map((path) => ({ path, status: 'conflict' as const })),
      ...rest([
        ...s.modified.map((path) => ({ path, status: 'modified' as const })),
        ...s.deleted.map((path) => ({ path, status: 'deleted' as const })),
        ...s.untracked.map((path) => ({ path, status: 'untracked' as const })),
      ]),
    ],
  }
}

/** Whether a command given `paths` reaches `file`: named itself, below a named folder, or `.`. */
function covers(paths: string[]): (file: string) => boolean {
  const sent = new Set(paths)
  return (file) => {
    for (let i = file.length; i > 0; i = file.lastIndexOf('/', i - 1)) if (sent.has(file.slice(0, i))) return true
    return sent.has('.')
  }
}

const OPERATION_NAME = { merge: 'A merge', rebase: 'A rebase', cherry_pick: 'Copying a version', revert: 'An undo' } as const

/** Where the person decides the files. A stopped undo has no resolve page: it is decided from here. */
const OPERATION_LINK: Partial<Record<keyof typeof OPERATION_NAME, string>> = { merge: '/branches/merge', rebase: '/settings/advanced', cherry_pick: '/settings/advanced' }

/** What to tell the person when an operation stopped part-way; null when none did. */
export function stoppedOperation(s: StatusReport | null): { kind: keyof typeof OPERATION_NAME; link: string | null; title: string; detail: string } | null {
  const op = s?.operation
  if (!op) return null
  const n = s.unresolved?.length ?? 0
  return {
    kind: op.kind,
    link: OPERATION_LINK[op.kind] ?? null,
    title: `${OPERATION_NAME[op.kind]} is in progress`,
    detail: n ? `${n} ${n === 1 ? 'file needs' : 'files need'} a decision.` : 'Every file is decided.',
  }
}

/** Changes view state: groups, tree/flat rows, selection, stage + commit. */
export const useChangesStore = defineStore('changes', () => {
  const repo = useRepoStore()
  const ops = useOpsStore()

  const mode = ref<ViewMode>(load<ViewMode>('tw.changes.mode', 'tree'))
  const collapsed = ref<ReadonlySet<string>>(new Set())
  const selected = shallowRef<ReadonlySet<string>>(new Set())
  const anchor = ref<string | null>(null)
  const message = ref('')
  const busy = ref<'add' | 'commit' | 'unstage' | 'undo' | null>(null)
  /** Include options for the next stage (the person's ticks, kept until changed). */
  const addOpts = reactive({ all: false, dryRun: false, force: false, update: false, ignoreRemoval: false })
  /** What the last preview said; cleared by the next real action. */
  const preview = ref<string | null>(null)
  const error = ref<ApiError | null>(null)

  watch(mode, (m) => save('tw.changes.mode', m))
  watch(
    () => repo.path,
    () => {
      error.value = null
      preview.value = null
      marked.value = null
    },
  )

  const stopped = computed(() => stoppedOperation(repo.status))
  const entries = computed(() => entriesOf(repo.status))
  /** Staged and not-staged files as one list; `included` = staged. */
  const list = computed(() => mergeChanges(entries.value.staged, entries.value.unstaged))
  const rows = computed<Row[]>(() => (mode.value === 'tree' ? flattenTree(buildTree(list.value), collapsed.value) : flatRows(list.value)))
  const includedCount = computed(() => list.value.filter((e) => e.included).length)

  const counts = computed(() => ({
    staged: entries.value.staged.length,
    unstaged: entries.value.unstaged.length,
    total: entries.value.staged.length + entries.value.unstaged.length,
  }))

  // Selection ------------------------------------------------------------

  /** Click semantics: plain = only this row, Ctrl = toggle, Shift = range from the anchor. */
  function select(path: string, mods: { ctrl?: boolean; shift?: boolean } = {}) {
    const key = rowKey(path)
    const list = rows.value
    const next = new Set(selected.value)
    const anchorKey = anchor.value
    if (mods.shift && anchorKey) {
      const a = list.findIndex((r) => rowKey(r.node.path) === anchorKey)
      const b = list.findIndex((r) => rowKey(r.node.path) === key)
      if (a >= 0 && b >= 0) {
        if (!mods.ctrl) next.clear()
        for (let i = Math.min(a, b); i <= Math.max(a, b); i++) next.add(rowKey(list[i]!.node.path))
      }
    } else if (mods.ctrl) {
      if (!next.delete(key)) next.add(key)
      anchor.value = key
    } else {
      next.clear()
      next.add(key)
      anchor.value = key
    }
    selected.value = next
  }

  function selectAll() {
    selected.value = new Set(rows.value.map((r) => rowKey(r.node.path)))
  }

  function clearSelection() {
    selected.value = new Set()
    anchor.value = null
  }

  function toggleFolder(path: string) {
    const next = new Set(collapsed.value)
    if (!next.delete(path)) next.add(path)
    collapsed.value = next
  }

  /** Files covered by the selection (folders expand to their files). */
  const selectedFiles = computed<SelectedFile[]>(() => {
    const out = new Map<string, SelectedFile>()
    const byPath = new Map<string, TreeNode>()
    for (const r of rows.value) byPath.set(r.node.path, r.node)
    for (const key of selected.value) {
      const node = byPath.get(key.slice(LIST.length + 1))
      if (!node) continue
      for (const f of node.isDir ? descendants(node) : [node]) {
        out.set(f.path, { path: f.path, status: f.status ?? 'modified', group: f.included ? 'staged' : 'unstaged', size: f.size })
      }
    }
    return [...out.values()]
  })

  // Drop selection entries that vanished after a refresh.
  watch(rows, (r) => {
    if (!selected.value.size) return
    const live = new Set<string>()
    for (const x of r) live.add(rowKey(x.node.path))
    const kept = [...selected.value].filter((k) => live.has(k))
    if (kept.length !== selected.value.size) selected.value = new Set(kept)
  })

  // Mutations -------------------------------------------------------------

  const adding = computed(() => ops.running.find((o) => o.kind === 'add'))

  /** An undecided text file picked on its own that still has, or may have, clash markers: ask first. */
  const marked = shallowRef<{ path: string; include: () => unknown } | null>(null)

  /** Whether `path` may still hold clash markers: the working file against HEAD, as Compare reads it. */
  async function mayBeMarked(root: string, path: string): Promise<boolean> {
    try {
      const file = (await api.diffFile(root, null, null, false, path))?.files.find((f) => f.path === path)
      // No difference from HEAD: nothing was written into it. Media is never written into.
      if (!file || file.binary || file.text?.kind === 'binary') return false
      if (!file.text || file.text.kind !== 'text' || file.text.truncated) return true
      return file.text.hunks.some((h) => h.lines.some((l) => l.kind === '+' && /^(<{7}|>{7})( |$)/.test(l.text)))
    } catch {
      return true
    }
  }

  /** `opts`: the add choices; a Retry passes those of the first start. */
  async function stagePaths(paths: string[], label: string, opts = { ...addOpts }, checked = false) {
    if (!repo.path || busy.value || !paths.length) return
    const root = repo.path
    // Only a file picked on its own is decided: a folder or a bulk action leaves it, and says so.
    const undecided = new Set(repo.status?.unresolved)
    const single = paths.length === 1 && undecided.has(paths[0]!)
    const covered = covers(paths)
    const left = single ? 0 : [...undecided].filter(covered).length
    // While anything is undecided, "." or a folder could decide it: send the other files by name.
    const send = single || !undecided.size ? paths : entries.value.unstaged.filter((e) => !undecided.has(e.path) && covered(e.path)).map((e) => e.path)
    const waiting = `${plural(left, 'file')} still ${left === 1 ? 'needs' : 'need'} a decision. Tick ${left === 1 ? 'it' : 'each one'} to decide it.`
    // The given label counts the undecided files too.
    const title = left ? 'Including files' : label
    if (!send.length) return void useToast().push({ kind: 'info', title: 'Nothing was included', description: left ? waiting : 'There is nothing new to include.' })
    busy.value = 'add'
    if (single && !checked && !opts.dryRun && (await mayBeMarked(root, send[0]!))) {
      busy.value = null
      if (stillOpen(root)) marked.value = { path: send[0]!, include: () => stagePaths(paths, label, opts, true) }
      return
    }
    error.value = null
    preview.value = null
    let dry = 0
    let done = 0
    let id = ''
    try {
      await ops.track(
        { kind: 'add', label: title, bannered: true, retry: sameRepo(root, () => void stagePaths(paths, label, opts)), cancel: () => api.cancelOp(id) },
        async (report, opId) => {
          id = opId
          const join = new ProgressJoin()
          for (const batch of batchPaths(send)) {
            const r = await api.add(root, batch, { ...opts }, (p) => report(join.map(p)), opId)
            join.next()
            done += batch.length
            if (opts.dryRun) dry += r.added + r.modified + r.deleted
          }
        },
        () => (opts.dryRun ? `Preview: ${plural(dry, 'file')} would be included` : left ? waiting : label.replace(/^Including/, 'Included')),
        () => !!left,
      )
      if (!stillOpen(root)) return
      if (opts.dryRun) preview.value = `Preview only: ${dry} ${dry === 1 ? 'file' : 'files'} would be included. Nothing changed.`
      else clearSelection()
    } catch (e) {
      if (!stillOpen(root)) return lateError(title, root, e)
      const err = toApiError(e)
      // Each step writes the index once, at its end: a stopped step includes nothing,
      // but steps that already finished stay included.
      if (err.code === 'cancelled') preview.value = `Stopped. ${done} of ${plural(send.length, 'file')} ${done === 1 ? 'was' : 'were'} included. You can include the rest later.`
      else error.value = err
    } finally {
      busy.value = null
      await repo.refresh()
    }
  }

  const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'}`

  const nodeOf = (path: string) => rows.value.find((r) => r.node.path === path)?.node

  /** Include or exclude one row (a folder covers every file below it). */
  function toggleInclude(path: string) {
    const n = nodeOf(path)
    if (!n) return
    // Undecided files below a folder are not there to be included, so they do not keep it from being excluded.
    const undecided = (repo.status?.unresolved ?? []).filter(covers([path])).length
    if (includeAction(tickOf({ count: n.count - undecided, included: n.included })) === 'unstage') return unstagePaths([path], `Excluding ${plural(n.count, 'file')}`)
    return stagePaths([path], `Including ${plural(n.count - n.included, 'file')}`)
  }

  /** Include (stage) or exclude (unstage) known paths, e.g. a file picked in the explorer. */
  function setIncluded(paths: string[], on: boolean) {
    return on ? stagePaths(paths, `Including ${plural(paths.length, 'file')}`) : unstagePaths(paths, `Excluding ${plural(paths.length, 'item')}`)
  }

  /** Selected rows (a folder stays one path; the CLI takes everything under it). */
  const selectedPaths = () => [...selected.value].map((k) => k.slice(LIST.length + 1))
  const selectedCount = computed(() => selected.value.size)

  function includeSelected() {
    const paths = selectedPaths()
    const n = paths.reduce((t, p) => t + (nodeOf(p)?.count ?? 1) - (nodeOf(p)?.included ?? 0), 0)
    return stagePaths(paths, `Including ${plural(n, 'file')}`)
  }

  function excludeSelected() {
    const paths = selectedPaths()
    return unstagePaths(paths, `Excluding ${plural(paths.length, 'item')}`)
  }

  /** Include everything that is not yet included. */
  function stageAll() {
    return stagePaths(['.'], `Including ${plural(counts.value.unstaged, 'file')}`)
  }

  /** Something to save: included files. Never while an operation is stopped: it has its own way to finish. */
  const canSave = computed(() => !stopped.value && counts.value.staged > 0)

  /** `asked`: a Retry saves under the message it was first given, whatever the draft says now. */
  async function commit(asked?: string) {
    const text = asked ?? message.value.trim()
    if (!repo.path || busy.value || !text || !canSave.value) return
    const root = repo.path
    busy.value = 'commit'
    error.value = null
    preview.value = null
    let publishNow = false
    const label = `Save version "${text.split('\n')[0]!.slice(0, 40)}"`
    expireUndo()
    const undo = undoCommit(root, label)
    try {
      await ops.track(
        { kind: 'commit', bannered: true, label, retry: sameRepo(root, () => void commit(text)), action: undo.action },
        async () => {
          // No Undo for the first version, or for one that is about to be published.
          const before = repo.status?.branch.has_commits && !isPendingPublish(root) ? await headOid(root) : undefined
          const made = await api.commit(root, text)
          if (before && made.oid) await undo.made(before, made.oid)
          return made
        },
        () => plural(counts.value.staged, 'file') + ' saved',
      )
      if (message.value.trim() === text) message.value = ''
      if (stillOpen(root)) clearSelection()
      publishNow = takePendingPublish(root)
    } catch (e) {
      if (stillOpen(root)) error.value = toApiError(e)
      else lateError(label, root, e)
    } finally {
      busy.value = null
      await repo.refresh()
    }
    // A repository made with "Share on a server": the first saved version also goes to that server.
    if (publishNow && repo.path === root) {
      const sync = (await import('./sync')).useSyncStore()
      if (!sync.loaded) await sync.refresh()
      void sync.publish()
    }
  }

  /** HEAD's id, or undefined when it cannot be read (then there is simply no Undo). */
  const headOid = (root: string) =>
    api.log(root, 0, 1, false).then((r) => r.commits[0]?.oid, () => undefined)

  /**
   * Undo of a save: move back to the version before it, which leaves its files included.
   * Made before the save; `made` tells it what was saved, without which there is no Undo.
   */
  function undoCommit(root: string, label: string) {
    let done: { before: string; oid: string; branch: string | null } | undefined
    const title = `Undo ${label}`
    const offer = undoOffer(
      root,
      title,
      // Accepted limits: a version the CLI sent to a remote other than the upstream can be missed once that
      // remote branch moves on, and the CLI can move HEAD between this check and the reset (see the reflog).
      async () => {
        const { before, oid, branch } = done!
        const [log, head, far] = await Promise.all([api.log(root, 0, 1, false), headBranch(root), api.branchList(root, true)])
        const c = log.commits[0]
        // Sent already (by this app or another program): level with the upstream or not known to be ahead of it, or on a remote branch.
        const sent = (!!head.entry?.upstream && !head.entry.ahead) || far.branches.some((b) => b.remote && b.oid === oid)
        return !sent && head.current === branch && c?.oid === oid && c.parents.length === 1 && c.parents[0] === before
      },
      async (again) => {
        busy.value = 'undo'
        try {
          await ops.track(
            { kind: 'other', label: title, retry: again },
            () => api.reset(root, done!.before, 'soft'),
            () => 'Undone. The files are included again.',
          )
        } catch {
          // ops.track has shown the error.
        } finally {
          busy.value = null
          await repo.refresh()
          const history = useHistoryStore()
          if (history.loaded) await history.reload()
        }
      },
    )
    return {
      action: () => (done ? offer() : undefined),
      made: (before: string, oid: string) =>
        headBranch(root).then(
          (h) => void (done = { before, oid, branch: h.current }),
          () => {},
        ),
    }
  }

  /** Take paths out of the staging area; files stay as they are. */
  async function unstagePaths(paths: string[], label: string) {
    if (!repo.path || busy.value || !paths.length) return
    const root = repo.path
    busy.value = 'unstage'
    error.value = null
    preview.value = null
    // Never "." or a folder: that would also make the engine forget every undecided file below.
    const covered = covers(paths)
    const send = list.value.filter((e) => e.included && covered(e.path)).map((e) => e.path)
    const asked = send.length
    if (!asked) {
      busy.value = null
      return void useToast().push({ kind: 'info', title: 'Nothing was excluded', description: 'None of these files is included.' })
    }
    // The person is told what the engine says it took out, not how many rows were sent.
    let excluded = 0
    try {
      await ops.track(
        { kind: 'other', label, bannered: true, retry: sameRepo(root, () => void unstagePaths(paths, label)) },
        async () => {
          let done = 0
          for (const batch of batchPaths(send)) {
            try {
              excluded += (await api.unstage(root, batch)).unstaged ?? 0
            } catch (e) {
              if (!done) throw e
              throw partly(`Only ${excluded} of ${asked} files were excluded.`, toApiError(e))
            }
            done += batch.length
          }
        },
        () => (!excluded ? (asked === 1 ? `${send[0]} was not excluded; it is still included.` : 'Nothing was excluded') : excluded < asked ? `Excluded ${excluded} of ${asked} files` : `Excluded ${plural(excluded, 'file')}`),
        () => excluded < asked,
      )
      if (stillOpen(root)) clearSelection()
    } catch (e) {
      if (stillOpen(root)) error.value = toApiError(e)
      else lateError(label, root, e)
    } finally {
      busy.value = null
      await repo.refresh()
    }
  }

  const unstageAll = () => unstagePaths(['.'], `Excluding ${plural(counts.value.staged, 'file')}`)

  return {
    stopped,
    marked,
    mode,
    addOpts,
    preview,
    canSave,
    unstageAll,
    toggleInclude,
    setIncluded,
    includeSelected,
    excludeSelected,
    selectedCount,
    includedCount,
    list,
    collapsed,
    selected,
    message,
    busy,
    error,
    entries,
    rows,
    counts,
    selectedFiles,
    adding,
    select,
    selectAll,
    clearSelection,
    toggleFolder,
    stageAll,
    commit,
  }
})

function descendants(n: TreeNode): TreeNode[] {
  return n.isDir ? n.children.flatMap(descendants) : [n]
}
