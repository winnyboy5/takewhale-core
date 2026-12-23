import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'

const api = vi.hoisted(() => ({}) as Record<string, ReturnType<typeof vi.fn>>)
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))

import TagsStashView from '@/views/TagsStashView.vue'
import { useToast } from '@/components/useToast'
import { useRebaseStore } from '@/stores/advanced'
import { useBranchesStore } from '@/stores/branches'
import { useChangesStore } from '@/stores/changes'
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
const status = (kind: 'merge' | 'rebase' | 'revert', theirs: string, unresolved: string[]) =>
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
    ['edit', 'remoteRemove', () => useSyncStore().removeRemote('origin'), () => useSyncStore().actionError],
    ['showRemote', 'remoteShow', () => useSyncStore().showRemote('origin'), () => useSyncStore().actionError],
    ['run', 'fetch', () => useSyncStore().run('fetch'), () => useSyncStore().actionError],
  ])('sync %s: nothing lands in the project now open', async (_name, call, act, banner) => {
    useServerStore().preflight = vi.fn().mockResolvedValue({ ok: true }) as never
    for (const outcome of ['done', 'fail'] as const) {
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

  it.each([
    [[], []],
    [['build/x'], ['a.psd', 'b.psd']],
  ])('everything picked with ignored files %j sends %j', async (ignored, sent) => {
    api.stashSave = vi.fn().mockResolvedValue({ oid: 'aa' })
    useRepoStore().status = { branch: { name: 'main', has_commits: true }, staged: [], modified: ['a.psd', 'b.psd'], deleted: [], untracked: [], ignored, summary: { staged: 0, modified: 2, deleted: 0, untracked: 0 } } as never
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
