import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'

const api = vi.hoisted(() => ({}) as Record<string, ReturnType<typeof vi.fn>>)
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))

import TagsStashView from '@/views/TagsStashView.vue'
import AdvancedView from '@/views/AdvancedView.vue'
import UndoDialogs from '@/views/history/UndoDialogs.vue'
import SaveDock from '@/views/changes/SaveDock.vue'
import OpRow from '@/shell/OpRow.vue'
import { useOpsStore } from '@/stores/ops'
import { useToast } from '@/components/useToast'
import { usePickStore, useRebaseStore, useVersionsStore } from '@/stores/advanced'
import { useBranchesStore } from '@/stores/branches'
import { useChangesStore } from '@/stores/changes'
import { useCompareStore } from '@/stores/compare'
import { toEntries } from '@/stores/files'
import { partly } from '@/lib/errorText'
import { useLocksStore } from '@/stores/locks'
import { useMergeStore } from '@/stores/merge'
import { useRepoStore } from '@/stores/repo'
import { useServerStore } from '@/stores/server'
import { useSyncStore } from '@/stores/sync'
import { useTagsStashStore } from '@/stores/tagsStash'
import { useUndoStore } from '@/stores/undo'

enableAutoUnmount(afterEach)
const boom = { code: 'error', message: 'it broke' }

beforeEach(() => {
  setActivePinia(createPinia())
  for (const t of [...useToast().items.value]) useToast().dismiss(t.id)
  for (const k of Object.keys(api)) delete api[k]
  Object.assign(api, {
    log: vi.fn().mockResolvedValue({ commits: [], refs: [] }),
    branchList: vi.fn().mockResolvedValue({ current: 'main', branches: [{ name: 'main', oid: 'aa' }] }),
    remoteList: vi.fn().mockResolvedValue({ remotes: [] }),
    lockList: vi.fn().mockResolvedValue({ locks: [] }),
    stashList: vi.fn().mockResolvedValue({ stashes: [] }),
    tagList: vi.fn().mockResolvedValue({ tags: [] }),
  })
  useRepoStore().path = '/repos/a'
  useRepoStore().refresh = vi.fn() as never
})

/** A call that answers only when `done` or `fail` is called. */
function late<T>() {
  let done!: (v: T) => void
  let fail!: (e: unknown) => void
  const promise = new Promise<T>((ok, no) => ((done = ok), (fail = no)))
  return { promise, done, fail }
}
const switchProject = () => (useRepoStore().path = '/repos/b')
const toasts = () => useToast().items.value.map((t) => `${t.title} ${t.description}`).join('\n')
const report = (status: string, conflicts: string[] = [], commit: string | null = null) => ({ status, conflicts, conflict_commit: commit })
const status = (kind: 'merge' | 'rebase' | 'revert' | 'cherry_pick', theirs: string, unresolved: string[]) =>
  (useRepoStore().status = { branch: { name: 'main' }, operation: { kind, ours: 'main', ours_commit: 'oo', theirs }, unresolved } as never)
const mergeConflict = { action: 'merge', status: 'conflict', oid: null, conflicts: ['a.psd', 'b.fbx'].map((path) => ({ path, state: 'unresolved', kind: 'modify_modify' })) }

describe('a project switch during the refresh after an action', () => {
  it('drops the result', async () => {
    const refresh = late<void>()
    useRepoStore().refresh = vi.fn(() => refresh.promise) as never
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    const m = useMergeStore()
    const run = m.start('fx', 'recursive')
    await flushPromises()
    switchProject()
    refresh.done()
    expect(await run).toBe(false)
    expect(m.active).toBe(false)
  })
})

describe('the operation moved on in a terminal', () => {
  it('rebase stopped on the next version: new files and commit, no old target', async () => {
    api.rebaseStart = vi.fn().mockResolvedValue(report('conflict', ['a.psd'], 'c1'))
    const r = useRebaseStore()
    await r.start('feature')
    status('rebase', 'c2', ['b.psd'])
    await nextTick()
    expect(r.clashes).toEqual([{ path: 'b.psd', resolved: null }])
    expect(r.conflictCommit).toBe('c2')
    expect(r.sideNames.ours).toBe('the other branch')
  })

  it('merge: a file no longer unresolved counts as decided', async () => {
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    status('merge', 'bb', ['b.fbx'])
    await nextTick()
    expect(m.conflicts.map((c) => c.resolved)).toEqual(['staged', null])
  })

  it('merge: another one forgets the old name and commit', async () => {
    const m = useMergeStore()
    status('merge', 'c1', ['a.psd'])
    await nextTick()
    status('merge', 'c2', ['z.psd'])
    await nextTick()
    expect(m.conflicts.map((c) => c.path)).toEqual(['z.psd'])
    expect(m.theirsCommit).toBe('c2')
    expect(m.theirsName).toBeNull()
  })

  it('undo: the clashing files follow the status', async () => {
    const u = useUndoStore()
    status('revert', 'c1', ['a.psd', 'b.psd'])
    await nextTick()
    status('revert', 'c2', ['c.psd'])
    await nextTick()
    expect(u.revertConflicts).toEqual(['c.psd'])
  })

  it("the rebase's branch name does not reach another project", async () => {
    api.rebaseStart = vi.fn().mockResolvedValue(report('conflict', ['a.psd'], 'c1'))
    const r = useRebaseStore()
    await r.start('branch-of-a')
    switchProject()
    await nextTick()
    expect(r.sideNames.ours).toBe('the other branch')
  })
})

describe('late failures of another project', () => {
  it('a preflight refusal is not shown', async () => {
    const gate = late<unknown>()
    useServerStore().preflight = vi.fn(() => gate.promise) as never
    const s = useSyncStore()
    const run = s.run('fetch')
    switchProject()
    await nextTick()
    gate.done({ ok: false, error: boom })
    await run
    expect(s.actionError).toBeNull()
  })

  it.each([
    ['exclude', 'unstage', () => useChangesStore().unstageAll(), () => useChangesStore().error],
    ['include', 'add', () => useChangesStore().stageAll(), () => useChangesStore().error],
    ['branch', 'branchDelete', () => useBranchesStore().remove('x'), () => useBranchesStore().actionError],
    ['branch details', 'branchShow', () => useBranchesStore().show('x'), () => useBranchesStore().actionError],
    ['unlock', 'lockUnlock', () => useLocksStore().unlock({ lock_id: '1', path: 'a' } as never, false), () => useLocksStore().actionError],
  ])('%s: the failure does not land in the project now open', async (_name, call, act, banner) => {
    changed(['a.psd'])
    const answer = late<unknown>()
    api[call] = vi.fn(() => answer.promise)
    banner()
    const run = act()
    await flushPromises()
    switchProject()
    await nextTick()
    answer.fail(boom)
    await run
    expect(banner()).toBeNull()
  })

  it('changes: an error already shown goes away with its project', async () => {
    changed(['a.psd'])
    api.unstage = vi.fn().mockRejectedValue(boom)
    const c = useChangesStore()
    await c.unstageAll()
    expect(c.error).not.toBeNull()
    switchProject()
    await nextTick()
    expect(c.error).toBeNull()
  })

  it('an action of another project still says that it failed', async () => {
    const answer = late<unknown>()
    api.merge = vi.fn(() => answer.promise)
    const run = useMergeStore().start('fx', 'recursive')
    switchProject()
    answer.fail(boom)
    await run
    expect(toasts()).toContain('/repos/a')
  })

  it.each([
    ['edit', 'remoteRemove', () => useSyncStore().removeRemote('origin'), () => useSyncStore().actionError, ['done', 'fail']],
    ['showRemote', 'remoteShow', () => useSyncStore().showRemote('origin'), () => useSyncStore().actionError, ['done', 'fail']],
    ['run', 'fetch', () => useSyncStore().run('fetch'), () => useSyncStore().actionError, ['fail']],
  ] as const)('sync %s: nothing lands in the project now open', async (_name, call, act, banner, outcomes) => {
    useServerStore().preflight = vi.fn().mockResolvedValue({ ok: true }) as never
    for (const outcome of outcomes) {
      useRepoStore().path = '/repos/a'
      await nextTick()
      const answer = late<unknown>()
      api[call] = vi.fn(() => answer.promise)
      const run = act()
      await flushPromises()
      switchProject()
      await nextTick()
      answer[outcome](outcome === 'fail' ? boom : { remotes: [{ name: 'late' }] })
      await run
      expect(banner()).toBeNull()
      expect(useSyncStore().remotes).toEqual([])
      expect(useSyncStore().detail).toBeNull()
    }
  })
})

describe('shelve', () => {
  it('counts the stashes made, not the calls', async () => {
    api.stashSave = vi.fn().mockResolvedValueOnce({ oid: null }).mockResolvedValue({ oid: 'aa' })
    const long = Array.from({ length: 3 }, (_, i) => `${i}/${'a'.repeat(15_000)}`)
    await useTagsStashStore().save('', false, long)
    expect(toasts()).toContain('Set aside in 2 parts; restore all 2')
  })

  const short = ['a.psd', 'b.psd']
  const tooLong = [`a/${'a'.repeat(15_000)}`, `b/${'a'.repeat(15_000)}`]
  it.each([
    ['fit one call', [], short, short],
    ['are too long for one call', [], tooLong, []],
    ['are too long, with ignored files', ['build/x'], tooLong, tooLong.slice(0, 1)],
  ])('everything picked, the paths %s', async (_name, ignored, modified, sent) => {
    api.stashSave = vi.fn().mockResolvedValue({ oid: 'aa' })
    useRepoStore().status = { branch: { name: 'main', has_commits: true }, staged: [], modified, deleted: [], untracked: [], ignored, summary: { staged: 0, modified: 2, deleted: 0, untracked: 0 } } as never
    const w = mount(TagsStashView, { props: { only: 'stash' } })
    await flushPromises()
    for (const box of w.find('[data-testid="stash-files"]').findAll('[role="checkbox"]')) await box.trigger('click')
    await w.find('[data-testid="stash-files"]').element.closest('form')!.dispatchEvent(new Event('submit'))
    await flushPromises()
    expect(api.stashSave.mock.calls[0]?.[3]).toEqual(sent)
  })
})

/** The store's own status read is the one under test: no stubbed `refresh`. */
function realRepo() {
  setActivePinia(createPinia())
  api.allowRepo = vi.fn().mockResolvedValue(null)
  api.lastRepoSet = vi.fn().mockResolvedValue(null)
  useRepoStore().path = '/repos/a'
  return useRepoStore()
}
const read = (kind: 'merge' | null, unresolved: string[] = [], root = '/repos/a') => ({ root, branch: { name: 'main' }, operation: kind && { kind, ours: 'main', ours_commit: 'oo', theirs: 'c1' }, unresolved }) as never
const errorToasts = () => useToast().items.value.filter((t) => t.kind === 'error')

describe('the status is read again when no result is applied', () => {
  it('a failed merge start that left the merge stopped is shown', async () => {
    realRepo()
    api.merge = vi.fn().mockRejectedValue(boom)
    api.repoStatus = vi.fn(async () => read('merge', ['a.psd']))
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    expect(m.active).toBe(true)
  })

  it('the stopped merge of the project switched to during an action is shown', async () => {
    const repo = realRepo()
    const answer = late<unknown>()
    api.merge = vi.fn(() => answer.promise)
    api.repoStatus = vi.fn(async (p: string) => (p === '/repos/b' ? read('merge', ['a.psd'], '/repos/b') : read(null)))
    const m = useMergeStore()
    const run = m.start('fx', 'recursive')
    await repo.open('/repos/b')
    await flushPromises()
    answer.done({ action: 'merge', status: 'merged', oid: 'x', conflicts: [] })
    await run
    expect(m.active).toBe(true)
  })

  it('a failed cancel of a merge that is gone leaves the screen', async () => {
    const repo = realRepo()
    const m = useMergeStore()
    repo.status = read('merge', ['a.psd'])
    await nextTick()
    api.mergeControl = vi.fn().mockRejectedValue(boom)
    api.repoStatus = vi.fn(async () => read(null))
    await m.abort()
    expect(m.active).toBe(false)
  })
})

describe('while an action runs', () => {
  it('its own status read is left alone', async () => {
    const answer = late<unknown>()
    api.merge = vi.fn(() => answer.promise)
    const m = useMergeStore()
    const run = m.start('fx', 'recursive')
    status('merge', 'c1', ['a.psd'])
    await nextTick()
    expect(m.active).toBe(false)
    answer.done(mergeConflict)
    await run
  })

  it('"Keep" does not hold the other rows while the status is read', async () => {
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    api.mergeResolve = vi.fn().mockResolvedValue(null)
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    const read = late<void>()
    useRepoStore().refresh = vi.fn(() => read.promise) as never
    expect(await m.resolve('a.psd', 'ours')).toBe(true)
    expect(m.busy).toBe(false)
    expect(m.conflicts[0]!.resolved).toBe('ours')
    read.done()
  })
})

describe('decided marks follow the status', () => {
  it.each(['merge', 'rebase'] as const)('%s: a file unresolved again is undecided', async (kind) => {
    const state = () => (kind === 'merge' ? useMergeStore().conflicts : useRebaseStore().clashes)
    state()
    for (const unresolved of [['a.psd'], [], ['a.psd']]) {
      status(kind, 'c1', unresolved)
      await nextTick()
    }
    expect(state().map((c) => c.resolved)).toEqual([null])
  })
})

describe('late transfer and branch failures', () => {
  it.each([
    ['fetch', 'fetch', () => useSyncStore().run('fetch')],
    ['branch', 'branchDelete', () => useBranchesStore().remove('x')],
  ])('%s: exactly one error toast', async (_name, call, act) => {
    useServerStore().preflight = vi.fn().mockResolvedValue({ ok: true }) as never
    const answer = late<unknown>()
    api[call] = vi.fn(() => answer.promise)
    const run = act()
    await flushPromises()
    switchProject()
    await nextTick()
    answer.fail(boom)
    await run
    expect(errorToasts()).toHaveLength(1)
  })

  it('a send refused after a project switch still says why', async () => {
    const gate = late<unknown>()
    useServerStore().preflight = vi.fn(() => gate.promise) as never
    const run = useSyncStore().run('fetch')
    switchProject()
    await nextTick()
    gate.done({ ok: false, error: boom })
    await run
    expect(errorToasts()).toHaveLength(1)
    expect(toasts()).toContain('/repos/a')
  })

  it('a pull that clashes does not open the merge of the project now open', async () => {
    useServerStore().preflight = vi.fn().mockResolvedValue({ ok: true }) as never
    const answer = late<unknown>()
    api.pull = vi.fn(() => answer.promise)
    const run = useSyncStore().run('pull')
    await flushPromises()
    switchProject()
    await nextTick()
    answer.done(mergeConflict)
    await run
    expect(useMergeStore().active).toBe(false)
  })
})

it('a failed Undo of a switch, late: one toast', async () => {
  const branches = useBranchesStore()
  let switches = 0
  const answer = late<unknown>()
  api.branchList = vi.fn(async () => ({ current: switches ? 'fx' : 'main', branches: [{ name: 'main', oid: '1' }, { name: 'fx', oid: '2' }] }))
  api.branchSwitch = vi.fn(() => (switches++ ? answer.promise : Promise.resolve({})))
  await branches.switchTo('fx')
  await flushPromises()
  useToast().items.value.find((t) => t.action)!.action!.run()
  await flushPromises()
  expect(api.branchSwitch).toHaveBeenCalledTimes(2)
  switchProject()
  answer.fail(boom)
  await flushPromises()
  expect(errorToasts()).toHaveLength(1)
})

const changed = (staged: string[]) =>
  (useRepoStore().status = { branch: { name: 'main' }, operation: null, staged: staged.map((path) => ({ path, kind: 'modified' })), modified: [], deleted: [], untracked: [] } as never)
const noOperation = () => (useRepoStore().status = { branch: { name: 'main' }, operation: null, unresolved: [] } as never)

describe('excluding says what the engine took out', () => {
  const ways: [string, () => unknown][] = [
    ['everything', () => useChangesStore().unstageAll()],
    ['a folder row', () => useChangesStore().toggleInclude('art')],
    ['the selection', () => ((useChangesStore().selected = new Set(['changes:art'])), useChangesStore().excludeSelected())],
    ['the explorer', () => useChangesStore().setIncluded(['art'], false)],
  ]
  it.each(ways)('%s', async (_name, act) => {
    changed(['art/a.psd', 'art/b.psd'])
    api.unstage = vi.fn().mockResolvedValue({ unstaged: 1 })
    await act()
    expect(api.unstage!.mock.calls.map((c) => c[1])).toEqual([['art/a.psd', 'art/b.psd']])
    expect(toasts()).toContain('Excluded 1 of 2 files')
  })

  // What the engine answers today for one included deletion: it stays included.
  it('one file the engine did not take out is named', async () => {
    changed(['art/a.psd'])
    api.unstage = vi.fn().mockResolvedValue({ unstaged: 0 })
    await useChangesStore().unstageAll()
    expect(toasts()).toContain('art/a.psd was not excluded; it is still included.')
  })

  it.each([
    [2, 'Excluded 2 files'],
    [0, 'Nothing was excluded'],
  ])('%i taken out: %s', async (unstaged, said) => {
    changed(['art/a.psd', 'art/b.psd'])
    api.unstage = vi.fn().mockResolvedValue({ unstaged })
    await useChangesStore().unstageAll()
    expect(toasts()).toContain(said)
  })
})

describe('a stopped operation and the status', () => {
  it('merge: a clashing file missing from the list is added, the decisions stay', async () => {
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    status('merge', 'bb', ['b.fbx', 'c.wav'])
    await nextTick()
    expect(m.conflicts.map((c) => [c.path, c.resolved])).toEqual([['a.psd', 'staged'], ['b.fbx', null], ['c.wav', null]])
  })

  it('a restored cherry-pick: its files and commit, also those listed only later', async () => {
    const p = usePickStore()
    status('cherry_pick', 'c1', [])
    await nextTick()
    expect([p.active, p.conflictCommit]).toEqual([true, 'c1'])
    status('cherry_pick', 'c1', ['a.psd'])
    await nextTick()
    expect(p.clashes).toEqual([{ path: 'a.psd', resolved: null }])
    expect(p.canContinue).toBe(false)
  })

  it('merge: cancelled in a terminal, the old report goes', async () => {
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    status('merge', 'bb', ['a.psd'])
    await nextTick()
    noOperation()
    await nextTick()
    expect(m.last).toBeNull()
  })

  it('merge: cancelled here, its own report stays', async () => {
    api.merge = vi.fn().mockResolvedValue(mergeConflict)
    api.mergeControl = vi.fn().mockResolvedValue({ action: 'abort', status: 'aborted', oid: null, conflicts: [] })
    const m = useMergeStore()
    await m.start('fx', 'recursive')
    status('merge', 'bb', ['a.psd'])
    await nextTick()
    await m.abort()
    noOperation()
    await nextTick()
    expect(m.last?.status).toBe('aborted')
  })

  it.each([
    ['finished in a terminal', () => noOperation()],
    ['replaced by another', () => status('rebase', 'c2', ['b.psd'])],
  ])('rebase %s: "Stopped" goes', async (_name, next) => {
    api.rebaseStart = vi.fn().mockResolvedValue(report('conflict', ['a.psd'], 'c1'))
    const r = useRebaseStore()
    await r.start('feature')
    status('rebase', 'c1', ['a.psd'])
    await nextTick()
    next()
    await nextTick()
    expect(r.last).toBeNull()
  })

  it('"Needs you" ends with the operation', async () => {
    const ops = useOpsStore()
    const id = ops.begin({ kind: 'other', label: 'Merge fx' })
    ops.finish(id, 'Stopped', Date.now(), 'decide')
    const w = mount(OpRow, { props: { op: ops.ops[0]! } })
    status('merge', 'bb', ['a.psd'])
    await nextTick()
    expect(w.text()).toContain('Needs you')
    noOperation()
    await nextTick()
    expect(w.text()).not.toContain('Needs you')
  })

  it.each([
    ['cherry_pick', 'Copy a version'],
    ['rebase', 'Replay onto a branch'],
  ] as const)('the advanced page opens on the stopped %s', async (kind, tab) => {
    status(kind, 'c1', ['a.psd'])
    const w = mount(AdvancedView)
    await flushPromises()
    expect(w.find('[role="tab"][aria-selected="true"]').text()).toContain(tab)
  })
})

describe('a stopped undo and a discard', () => {
  const many = Array.from({ length: 2000 }, (_, i) => `f${i}.psd`)

  it('names eight files and counts the rest', async () => {
    const u = useUndoStore()
    u.revertConflicts = many
    u.discardFailed = many.map((path) => ({ path, message: 'in use' }))
    const w = mount(UndoDialogs)
    await flushPromises()
    for (const id of ['revert-stopped', 'discard-failed']) {
      const text = w.find(`[data-testid="${id}"]`).text()
      expect(text).toContain('2000')
      expect(text).toContain('and 1992 more')
      expect(text).not.toContain('f8.psd')
    }
  })

  it('a partly failed discard after a project switch names the project and the files', async () => {
    const answer = late<unknown>()
    api.restore = vi.fn(() => answer.promise)
    const u = useUndoStore()
    u.ask({ kind: 'discard', files: [{ path: 'a.psd', size: 1, isNew: false }] })
    const run = u.confirm()
    await flushPromises()
    switchProject()
    await nextTick()
    answer.done({ restored: [], deleted: [], failed: [{ path: 'a.psd', message: 'in use' }] })
    await run
    expect(toasts()).toContain('1 of 1 could not be discarded: a.psd (in /repos/a)')
  })

  it('skipping is not called continuing', async () => {
    api.revertControl = vi.fn().mockResolvedValue({ status: 'completed', conflicts: [] })
    await useUndoStore().revertControl('skip')
    expect(toasts()).toContain('Skip this version')
  })
})

describe('late answers of another project', () => {
  it.each([
    ['the version list', 'log', () => useVersionsStore().load(), () => useVersionsStore().error],
    ['stash details', 'stashShow', () => useTagsStashStore().showStash(0), () => useTagsStashStore().actionError],
    ['compare versions', 'log', () => useCompareStore().loadCommits(), () => useCompareStore().commitsError],
  ])('%s: the failure stays with its project', async (_name, call, act, banner) => {
    const answer = late<unknown>()
    api[call] = vi.fn(() => answer.promise)
    banner()
    const run = act()
    await flushPromises()
    switchProject()
    await nextTick()
    answer.fail(boom)
    await run
    expect(banner()).toBeNull()
  })

  it('a tag of the same name in the project now open keeps its own details', async () => {
    const old = late<unknown>()
    api.tagShow = vi.fn().mockReturnValueOnce(old.promise).mockResolvedValue({ name: 'v1', of: 'b' })
    const t = useTagsStashStore()
    const first = t.showTag('v1')
    switchProject()
    await nextTick()
    await t.showTag('v1')
    old.done({ name: 'v1', of: 'a' })
    await first
    expect(t.detail?.show).toEqual({ name: 'v1', of: 'b' })
  })
})

describe('a stopped undo', () => {
  // As the engine reports it. `art/bin.psd` clashed and was edited since the stop; `art/notes.txt`
  // clashed and holds markers (so it is in `staged` too); `art/done.psd` was decided and ticked;
  // `art/clean.txt` and `other.psd` have nothing to do with the clash; `art/added.psd` is new and
  // ticked, so Skip and Abandon delete it too; `new.psd` is new and not ticked, so it stays.
  const stopped = () =>
    (useRepoStore().status = {
      branch: { name: 'main' }, operation: { kind: 'revert', theirs: 'c1' }, unresolved: ['art/bin.psd', 'art/notes.txt'],
      staged: [{ path: 'art/notes.txt', kind: 'modified' }, { path: 'art/done.psd', kind: 'modified' }, { path: 'art/added.psd', kind: 'added' }],
      modified: ['art/bin.psd', 'art/clean.txt', 'other.psd'], deleted: [], untracked: ['new.psd'],
    } as never)
  const diff = (path: string, file: Record<string, unknown> | null) => ({ mode: 'working', from: 'c0', to: null, files: file ? [{ path, status: 'modified', binary: false, ...file }] : [] })
  const lines = (...text: string[]) => ({ text: { kind: 'text', truncated: false, hunks: [{ lines: text.map((t) => ({ kind: '+', text: t })) }] } })
  beforeEach(() => {
    api.add = vi.fn().mockResolvedValue({ added: 1, modified: 0, deleted: 0 })
    api.unstage = vi.fn().mockResolvedValue({ unstaged: 1 })
    api.diffFile = vi.fn(async (_r, _f, _t, _c, path: string) => diff(path, path.endsWith('.txt') ? lines('<<<<<<< ours', 'a', '>>>>>>> theirs') : { binary: true }))
  })
  const added = () => api.add!.mock.calls.map((c) => c[1])

  it('every undecided file is one row, not ticked', () => {
    stopped()
    const rows = useChangesStore().list.filter((e) => e.path === 'art/bin.psd' || e.path === 'art/notes.txt')
    expect(rows.map((e) => [e.path, e.status, e.included])).toEqual([['art/bin.psd', 'conflict', false], ['art/notes.txt', 'conflict', false]])
  })

  it('ticking media adds exactly it, without a question', async () => {
    stopped()
    await useChangesStore().toggleInclude('art/bin.psd')
    expect(added()).toEqual([['art/bin.psd']])
    expect(useChangesStore().marked).toBeNull()
  })

  it.each([
    ['holds markers', () => lines('<<<<<<< ours')],
    ['is too long to read', () => ({ text: { kind: 'too_large', truncated: false, hunks: [] } })],
  ])('a text file that %s is asked about first', async (_name, file) => {
    stopped()
    api.diffFile = vi.fn().mockResolvedValue(diff('art/notes.txt', file()))
    const c = useChangesStore()
    await c.toggleInclude('art/notes.txt')
    expect(added()).toEqual([])
    expect(c.marked?.path).toBe('art/notes.txt')
    await c.marked!.include()
    expect(added()).toEqual([['art/notes.txt']])
  })

  it.each([
    ['repaired', () => diff('art/notes.txt', lines('mended', '======='))],
    ['as it was', () => diff('art/notes.txt', null)],
  ])('a text file %s is not asked about', async (_name, answer) => {
    stopped()
    api.diffFile = vi.fn().mockResolvedValue(answer())
    await useChangesStore().toggleInclude('art/notes.txt')
    expect(added()).toEqual([['art/notes.txt']])
  })

  it('the question has an answer that includes the file', async () => {
    stopped()
    const w = mount(SaveDock, { attachTo: document.body })
    await useChangesStore().toggleInclude('art/notes.txt')
    await flushPromises()
    const dialog = document.querySelector('[role="alertdialog"]')!
    expect(dialog.textContent).toContain('art/notes.txt')
    ;[...dialog.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Include anyway')!.click()
    await flushPromises()
    expect(added()).toEqual([['art/notes.txt']])
    w.unmount()
  })

  it.each([
    ['Include all', () => useChangesStore().stageAll(), ['art/clean.txt', 'other.psd', 'new.psd']],
    ['a folder tick', () => useChangesStore().toggleInclude('art'), ['art/clean.txt']],
    ['Include selected', () => (useChangesStore().selectAll(), useChangesStore().includeSelected()), ['art/clean.txt', 'other.psd', 'new.psd']],
  ])('%s sends the other files by name and says how many wait', async (_name, act, sent) => {
    stopped()
    await act()
    expect(added()).toEqual([sent])
    expect(toasts()).toContain('2 files still need a decision')
  })

  it('a bulk action on undecided files alone sends nothing and says so', async () => {
    stopped()
    await useChangesStore().setIncluded(['art/bin.psd', 'art/notes.txt'], true)
    expect(added()).toEqual([])
    expect(toasts()).toContain('2 files still need a decision')
  })

  it.each([
    ['Exclude all', () => useChangesStore().unstageAll()],
    ['a folder tick', () => useChangesStore().toggleInclude('art')],
  ])('%s sends the included rows, never a dot or a folder', async (_name, act) => {
    useRepoStore().status = { branch: { name: 'main' }, operation: null, unresolved: ['art/bin.psd'], staged: [{ path: 'art/a.psd', kind: 'modified' }, { path: 'art/bin.psd', kind: 'modified' }], modified: [], deleted: [], untracked: [] } as never
    await act()
    expect(api.unstage!.mock.calls.map((c) => c[1])).toEqual([['art/a.psd']])
  })

  it('the explorer shows every undecided file as not included, also one the listing lacks', () => {
    const files = [{ path: 'a.psd', status: 'unchanged', size: 1, staged: false }, { path: 'b.txt', status: 'modified', size: 1, staged: true }]
    expect(toEntries(files as never, new Set(['a.psd', 'b.txt', 'gone.psd'])).map((e) => [e.path, e.status, e.included])).toEqual([['a.psd', 'conflict', false], ['b.txt', 'conflict', false], ['gone.psd', 'conflict', false]])
  })

  it.each([
    ['Skip this version', 'skip', '4 files (art/bin.psd, art/notes.txt, art/done.psd, art/added.psd)'],
    ['Abandon undo', 'abort', '6 files (art/bin.psd, art/notes.txt, art/done.psd, art/added.psd, art/clean.txt, other.psd)'],
  ])('%s asks first, naming what is lost', async (name, action, lost) => {
    api.revertControl = vi.fn().mockResolvedValue({ status: 'completed', conflicts: [] })
    stopped()
    const w = mount(UndoDialogs, { attachTo: document.body })
    await flushPromises()
    await w.findAll('[data-testid="revert-stopped"] button').find((b) => b.text() === name)!.trigger('click')
    await flushPromises()
    expect(api.revertControl).not.toHaveBeenCalled()
    const dialog = document.querySelector('[role="alertdialog"]')!
    expect(dialog.textContent).toContain(`: ${lost}. Files you never included are kept.`)
    ;[...dialog.querySelectorAll('button')].find((b) => b.textContent!.trim() === name)!.click()
    await flushPromises()
    expect(api.revertControl).toHaveBeenCalledWith('/repos/a', action)
  })
})

describe('what an error says', () => {
  it('a job that failed part-way keeps the code of its error', () => {
    expect(partly('Only 1 of 2 files were excluded.', { code: 'needs_input', message: 'locked' }).code).toBe('needs_input')
  })

  it.each([
    ['merge', async () => {
      api.merge = vi.fn().mockResolvedValue(mergeConflict)
      const m = useMergeStore()
      await m.start('fx', 'recursive')
      status('merge', 'bb', ['a.psd', 'b.fbx'])
      await m.resolve('a.psd', 'theirs')
      return m.error?.message
    }],
    ['rebase', async () => {
      api.rebaseStart = vi.fn().mockResolvedValue(report('conflict', ['a.psd'], 'c1'))
      status('rebase', 'c1', ['a.psd'])
      const r = useRebaseStore()
      await r.start('feature')
      await r.resolve('a.psd', 'theirs')
      return r.error?.message
    }],
  ])('%s: a side without the file is said in plain words', async (_name, act) => {
    api.mergeResolve = vi.fn().mockRejectedValue({ code: 'error', message: "Path 'a.psd' not found in revision 'c1'" })
    expect(await act()).toContain('has no file a.psd. The other choice works.')
  })
})
