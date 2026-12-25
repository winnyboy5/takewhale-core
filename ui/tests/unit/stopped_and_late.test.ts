import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { TriangleAlert } from 'lucide-vue-next'

const api = vi.hoisted(() => ({}) as Record<string, ReturnType<typeof vi.fn>>)
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))

import ActivityPill from '@/shell/ActivityPill.vue'
import MergeView from '@/views/MergeView.vue'
import { useToast } from '@/components/useToast'
import { useRebaseStore } from '@/stores/advanced'
import { useChangesStore } from '@/stores/changes'
import { useMergeStore } from '@/stores/merge'
import { useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useTagsStashStore } from '@/stores/tagsStash'
import { useUndoStore } from '@/stores/undo'

enableAutoUnmount(afterEach)

beforeEach(() => {
  setActivePinia(createPinia())
  for (const t of [...useToast().items.value]) useToast().dismiss(t.id)
  for (const k of Object.keys(api)) delete api[k]
  Object.assign(api, {
    log: vi.fn().mockResolvedValue({ commits: [], refs: [] }),
    branchList: vi.fn().mockResolvedValue({ current: 'main', branches: [{ name: 'main' }] }),
    stashList: vi.fn().mockResolvedValue({ stashes: [] }),
    tagList: vi.fn().mockResolvedValue({ tags: [] }),
  })
  useRepoStore().path = '/repos/a'
  useRepoStore().refresh = vi.fn() as never
})

const stopped = (kind: 'merge' | 'rebase' | 'revert', unresolved: string[]) =>
  ({ branch: { name: 'main' }, operation: { kind, ours: 'main', ours_commit: 'aa', theirs: 'bb' }, unresolved }) as never
const paths = Array.from({ length: 500 }, (_, i) => `art/${i}.png`)

/** A call that answers only when `done` is called. */
function late<T>() {
  let done!: (v: T) => void
  const promise = new Promise<T>((r) => (done = r))
  return { promise, done }
}

describe('a stopped operation is rebuilt from the status', () => {
  it('merge: the files to decide and their commit', () => {
    useRepoStore().status = stopped('merge', ['a.psd', 'b.fbx'])
    const m = useMergeStore()
    expect(m.active).toBe(true)
    expect(m.conflicts.map((c) => c.path)).toEqual(['a.psd', 'b.fbx'])
    expect(m.theirsCommit).toBe('bb')
  })

  it('rebase: the files and the replayed commit', () => {
    const r = useRebaseStore()
    useRepoStore().status = stopped('rebase', ['a.psd'])
    return nextTick().then(() => {
      expect(r.active).toBe(true)
      expect(r.clashes.map((c) => c.path)).toEqual(['a.psd'])
      expect(r.conflictCommit).toBe('bb')
    })
  })

  it('cleared once the operation is finished elsewhere, not while our own action runs', async () => {
    const repo = useRepoStore()
    repo.status = stopped('merge', ['a.psd'])
    const m = useMergeStore()
    const r = useRebaseStore()
    const answer = late<unknown>()
    api.mergeResolve = vi.fn().mockReturnValue(answer.promise)
    const run = m.resolve('a.psd', 'ours')
    repo.status = { branch: { name: 'main' }, operation: null } as never
    await nextTick()
    expect(m.active).toBe(true)
    answer.done(null)
    await run
    repo.status = { branch: { name: 'main' }, operation: null } as never
    await nextTick()
    expect(m.active).toBe(false)
    repo.status = stopped('rebase', ['a.psd'])
    await nextTick()
    expect(r.active).toBe(true)
    repo.status = { branch: { name: 'main' }, operation: null } as never
    await nextTick()
    expect(r.active).toBe(false)
    repo.status = stopped('revert', ['a.psd'])
    const u = useUndoStore()
    repo.status = { branch: { name: 'main' }, operation: null } as never
    await nextTick()
    expect(u.revertStopped).toBe(false)
  })

  it('undo: offered even with every file decided, and cleared for another project', async () => {
    useRepoStore().status = stopped('revert', [])
    const u = useUndoStore()
    expect(u.revertStopped).toBe(true)
    useRepoStore().status = stopped('revert', ['a.psd'])
    await nextTick()
    expect(u.revertConflicts).toEqual(['a.psd'])
    useRepoStore().path = '/repos/b'
    useRepoStore().status = null
    await nextTick()
    expect(u.revertStopped).toBe(false)
    expect(u.revertConflicts).toEqual([])
  })
})

describe('a late result of another project is dropped', () => {
  it('merge', async () => {
    const answer = late<unknown>()
    api.merge = vi.fn().mockReturnValue(answer.promise)
    const m = useMergeStore()
    const run = m.start('fx', 'recursive')
    useRepoStore().path = '/repos/b'
    answer.done({ action: 'merge', status: 'conflict', oid: null, conflicts: [{ path: 'a.psd', state: 'unresolved', kind: 'modify_modify' }] })
    expect(await run).toBe(false)
    expect(m.active).toBe(false)
    expect(m.conflicts).toEqual([])
  })

  it('undo of a version', async () => {
    const answer = late<unknown>()
    api.revert = vi.fn().mockReturnValue(answer.promise)
    const u = useUndoStore()
    u.ask({ kind: 'revert', rev: 'abc', summary: 'x' })
    const run = u.confirm()
    useRepoStore().path = '/repos/b'
    answer.done({ status: 'conflict', conflicts: ['a.psd'] })
    await run
    expect(u.revertConflicts).toEqual([])
  })
})

describe('many files go in several calls', () => {
  const files = paths.map((path) => ({ path, size: 1, isNew: false }))
  const report = { source: 'HEAD', restored: [], deleted: [], unstaged: [], failed: [] }

  it('discard: every path once, and a later failure reports what was not done', async () => {
    api.restore = vi.fn().mockResolvedValueOnce(report).mockRejectedValue({ code: 'error', message: 'it broke' })
    const u = useUndoStore()
    u.ask({ kind: 'discard', files })
    await u.confirm()
    expect(api.restore).toHaveBeenCalledTimes(2)
    expect(u.discardFailed.map((f) => f.path)).toEqual(paths.slice(200))
  })

  it('exclude: batches, and the error says how many were done', async () => {
    api.unstage = vi.fn().mockResolvedValueOnce({ unstaged: 200 }).mockRejectedValue({ code: 'error', message: 'it broke' })
    useRepoStore().status = { staged: paths.map((path) => ({ path, kind: 'added' })), modified: [], deleted: [], untracked: [] } as never
    const c = useChangesStore()
    c.selected = new Set(paths.map((p) => `changes:${p}`))
    await c.excludeSelected()
    expect(api.unstage).toHaveBeenCalledTimes(2)
    expect(c.error?.message).toContain('200 of 500')
  })

  it('shelve: one stash while the paths fit one command line', async () => {
    api.stashSave = vi.fn().mockResolvedValue({ oid: 'aa' })
    await useTagsStashStore().save('wip', false, paths)
    expect(api.stashSave.mock.calls.map((c) => c[3].length)).toEqual([500])
  })

  const long = Array.from({ length: 3 }, (_, i) => `${i}/${'a'.repeat(15_000)}`)

  it('shelve: parts above that, and the result says so', async () => {
    api.stashSave = vi.fn().mockResolvedValue({ oid: 'aa' })
    await useTagsStashStore().save('wip', false, long)
    expect(api.stashSave.mock.calls.map((c) => c[1])).toEqual(['wip (1 of 3)', 'wip (2 of 3)', 'wip (3 of 3)'])
    expect(useOpsStore().ops.at(-1)?.summary).toBe('Set aside in 3 parts; restore all 3 to get everything back')
  })

  it('shelve: a later part failing names what was set aside', async () => {
    api.stashSave = vi.fn().mockResolvedValueOnce({ oid: 'aa' }).mockRejectedValue({ code: 'error', message: 'it broke' })
    await useTagsStashStore().save('wip', false, long)
    expect(useOpsStore().ops.at(-1)?.error?.message).toContain('"wip (1 of 3)"')
  })
})

describe('the screens', () => {
  it.each([
    ['decide', 'needs you'],
    [true, '2 of 3 could not be discarded'],
  ] as const)('a result with warning %s is not shown as done', async (warn, text) => {
    const w = mount(ActivityPill)
    const ops = useOpsStore()
    const id = ops.begin({ kind: 'other', label: 'Job' })
    ops.finish(id, '2 of 3 could not be discarded', Date.now(), warn)
    await nextTick()
    expect(w.text()).toContain(text)
    expect(w.text()).not.toMatch(/done$/)
    expect(w.text().includes('needs you')).toBe(warn === 'decide')
    expect(w.findComponent(TriangleAlert).exists()).toBe(true)
  })

  it('cancelling a merge offers "Keep merging" as the safe choice', async () => {
    useRepoStore().status = stopped('merge', ['a.psd'])
    const w = mount(MergeView, { attachTo: document.body })
    await flushPromises()
    await w.findAll('button').find((b) => b.text() === 'Cancel merge')!.trigger('click')
    await flushPromises()
    expect(document.body.textContent).toContain('Keep merging')
  })
})
