import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'

const api = vi.hoisted(() => ({}) as Record<string, ReturnType<typeof vi.fn>>)
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))
const openPath = vi.hoisted(() => vi.fn())
vi.mock('@/shell/useOpenRepo', async (orig) => ({ ...(await orig<object>()), useOpenRepo: () => ({ openPath }) }))

import BranchesView from '@/views/BranchesView.vue'
import CommitDetail from '@/views/history/CommitDetail.vue'
import SyncView from '@/views/SyncView.vue'
import TagsStashView from '@/views/TagsStashView.vue'
import SettingRow from '@/views/settings/SettingRow.vue'
import CloneDialog from '@/views/welcome/CloneDialog.vue'
import { useToast } from '@/components/useToast'
import { router } from '@/router'
import { useAction } from '@/stores/action'
import { useBisectStore, usePickStore, useRebaseStore, useReflogStore } from '@/stores/advanced'
import { useBranchesStore } from '@/stores/branches'
import { useChangesStore } from '@/stores/changes'
import { useHistoryStore } from '@/stores/history'
import { useMaintenanceStore } from '@/stores/maintenance'
import { useMergeStore } from '@/stores/merge'
import { useRemoteBrowserStore } from '@/stores/remoteBrowser'
import { useRepoSettingsStore } from '@/stores/settings'
import { useLocksStore } from '@/stores/locks'
import { useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useSyncStore } from '@/stores/sync'
import { useTagsStashStore } from '@/stores/tagsStash'
import { useUndoStore } from '@/stores/undo'

enableAutoUnmount(afterEach)
const boom = { code: 'error', message: 'it broke' }
const lastOp = () => useOpsStore().ops.at(-1)!

const status = {
  root: '/repos/a',
  branch: { name: 'main', has_commits: false },
  staged: [{ path: 'a.psd', kind: 'added' }],
  modified: [],
  deleted: [],
  untracked: [],
  summary: { staged: 1, modified: 0, deleted: 0, untracked: 0 },
}

beforeEach(() => {
  setActivePinia(createPinia())
  for (const t of [...useToast().items.value]) useToast().dismiss(t.id)
  for (const k of Object.keys(api)) delete api[k]
  Object.assign(api, {
    status: vi.fn().mockResolvedValue(status),
    log: vi.fn().mockResolvedValue({ commits: [] }),
    branchList: vi.fn().mockResolvedValue({ current: 'main', branches: [{ name: 'main' }, { name: 'dev' }] }),
    remoteList: vi.fn().mockResolvedValue({ remotes: [] }),
    stashList: vi.fn().mockResolvedValue({ stashes: [] }),
    tagList: vi.fn().mockResolvedValue({ tags: [] }),
    lockList: vi.fn().mockResolvedValue({ locks: [] }),
    configList: vi.fn().mockResolvedValue({ entries: [] }),
    sparseList: vi.fn().mockResolvedValue({}),
    configSchema: vi.fn().mockResolvedValue({ keys: [] }),
    authRun: vi.fn().mockResolvedValue({}),
  })
  useRepoStore().path = '/repos/a'
  useRepoStore().status = status as never
  useRepoStore().refresh = vi.fn() as never
})

/** Make `api[call]` fail, whatever it is. */
const fails = (...calls: string[]) => calls.forEach((c) => (api[c] = vi.fn().mockRejectedValue(boom)))
const remote = { name: 'origin', url: 'https://x/repos/a' }

type Case = [name: string, call: string, act: () => unknown, banner?: () => unknown]
const branches = () => useBranchesStore().retry
const sync = () => useSyncStore().retry
const locks = () => useLocksStore().retry
const merge = () => useMergeStore().retry
const tags = () => useTagsStashStore().retry
const lock = { lock_id: 'L1', path: 'a.psd' } as never

const UNSAFE: Case[] = [
  ['apply a stash', 'stashApply', () => useTagsStashStore().apply(0, {})],
  ['apply a stash over changed files', 'stashApply', () => useTagsStashStore().apply(0, { force: true })],
  ['pop a stash', 'stashPop', () => useTagsStashStore().pop(0, {})],
  ['pop a stash over changed files', 'stashPop', () => useTagsStashStore().pop(0, { force: true })],
  ['drop a stash', 'stashDrop', () => useTagsStashStore().drop(0)],
  ['clear the stashes', 'stashClear', () => useTagsStashStore().clear()],
  ['set changes aside', 'stashSave', () => useTagsStashStore().save('x', true)],
  ['delete a tag', 'tagDelete', () => useTagsStashStore().deleteTag('v1')],
  ['replace a tag', 'tagCreate', () => useTagsStashStore().createTag('v1', { force: true }), tags],
  ['choose which files to keep', 'sparseSet', () => useRepoSettingsStore().applySparse(['art'], false)],
  ['keep every file', 'sparseDisable', () => useRepoSettingsStore().disableSparse()],
  ['save a setting', 'configSet', () => useRepoSettingsStore().setKey('k', 'v')],
  ['reset a setting', 'configUnset', () => useRepoSettingsStore().unsetKey('k')],
  ['cancel a rebase', 'sequencerControl', () => useRebaseStore().control('abort')],
  ['cancel a cherry-pick', 'sequencerControl', () => usePickStore().control('abort')],
  ['end a bisect', 'bisectReset', () => useBisectStore().reset()],
  ['restart a bisect', 'bisectStart', () => useBisectStore().start('HEAD', null, true)],
  ['start a merge', 'merge', () => useMergeStore().start('dev', 'auto' as never), merge],
  ['cancel a merge', 'mergeControl', () => useMergeStore().abort(), merge],
  ['abandon an undo', 'revertControl', () => useUndoStore().revertControl('abort'), () => useUndoStore().retry],
  ['skip a version of an undo', 'revertControl', () => useUndoStore().revertControl('skip'), () => useUndoStore().retry],
  ['clean up storage', 'gc', () => useMaintenanceStore().runGc(false, true)],
  ['repair the repository', 'fsck', () => useMaintenanceStore().runFsck({ repair: true, confirmed: true } as never)],
  ['clear undo history', 'reflogDelete', () => useReflogStore().forget('main')],
  ['trim undo history', 'reflogExpire', () => useReflogStore().trim('main', 5)],
  ['delete a branch', 'branchDelete', () => useBranchesStore().remove('dev', { mergedOnly: true }), branches],
  ['delete a branch anyway', 'branchDelete', () => useBranchesStore().remove('dev', { force: true, confirmed: true }), branches],
  ['rename a branch', 'branchRename', () => useBranchesStore().rename('dev', 'x'), branches],
  ['rename over a branch', 'branchRename', () => useBranchesStore().rename('dev', 'main', true), branches],
  ['protect a branch', 'branchProtect', () => useBranchesStore().protect('dev'), branches],
  ['switch over changed files', 'branchSwitch', () => useBranchesStore().switchTo('dev', { force: true, confirmed: true }), branches],
  ['release a lock', 'lockUnlock', () => useLocksStore().unlock(lock, false), locks],
  ['force a lock open', 'lockUnlock', () => useLocksStore().unlock(lock, true), locks],
  [
    'send over the server copy',
    'push',
    () => {
      useSyncStore().form.push.delete = true
      return useSyncStore().run('push', true)
    },
    sync,
  ],
  ['add a server address with a token', 'remoteAdd', () => useSyncStore().addRemote('origin', remote.url, { token: 'secret', fetch: true }), sync],
  ['remove a server address', 'remoteRemove', () => useSyncStore().removeRemote('origin'), sync],
  [
    'download over files in a folder',
    'download',
    () => {
      useSyncStore().remotes = [remote] as never
      const rb = useRemoteBrowserStore()
      rb.remoteName = 'origin'
      rb.selected = { name: 'a.psd', path: 'a.psd', size: 1 } as never
      return rb.download('/out')
    },
  ],
]

const SAFE: Case[] = [
  ['fetch', 'fetch', () => useSyncStore().run('fetch'), sync],
  ['get latest', 'pull', () => useSyncStore().run('pull'), sync],
  ['send', 'push', () => useSyncStore().run('push'), sync],
  ['save a version', 'commit', () => {
    const c = useChangesStore()
    c.message = 'first'
    return c.commit()
  }],
  ['lock a file', 'lockCreate', () => useLocksStore().lock('a.psd'), locks],
  ['create a branch', 'branchCreate', () => useBranchesStore().create('x'), branches],
  ['switch branch', 'branchSwitch', () => useBranchesStore().switchTo('dev'), branches],
  ['create a tag', 'tagCreate', () => useTagsStashStore().createTag('v1'), tags],
  ['finish a merge', 'mergeControl', () => useMergeStore().continue(), merge],
  ['check the repository', 'fsck', () => useMaintenanceStore().runFsck()],
  ['preview a clean-up', 'gc', () => useMaintenanceStore().runGc(true, false)],
  ['add a server address', 'remoteAdd', () => useSyncStore().addRemote('origin', remote.url, { fetch: true }), sync],
  ['include files', 'add', () => useChangesStore().stageAll()],
  ['exclude files', 'unstage', () => useChangesStore().unstageAll()],
  ['finish an undo', 'revertControl', () => useUndoStore().revertControl('continue'), () => useUndoStore().retry],
  ['verify', 'verify', () => useMaintenanceStore().runVerify()],
  ['check a remote', 'remoteShow', () => useSyncStore().showRemote('origin'), sync],
]

describe('Retry is off unless the action is safe to repeat without a question', () => {
  it.each(UNSAFE)('no Retry: %s', async (_, call, act, banner) => {
    fails(call)
    await act()
    await flushPromises()
    expect(api[call]).toHaveBeenCalled()
    expect(lastOp().status).toBe('failed')
    expect(lastOp().retry).toBeUndefined()
    expect(banner?.()).toBeUndefined()
  })

  it.each(SAFE)('Retry: %s', async (_, call, act, banner) => {
    fails(call)
    await act()
    await flushPromises()
    expect(lastOp().retry).toBeTypeOf('function')
    if (banner) expect(banner()).toBeTypeOf('function')
    lastOp().retry!()
    await flushPromises()
    expect(api[call]).toHaveBeenCalledTimes(2)
  })

  it.each(SAFE)('a Retry after another repository was opened only says so: %s', async (_, call, act, banner) => {
    fails(call)
    await act()
    await flushPromises()
    const retries = [lastOp().retry!, ...(banner ? [banner() as () => void] : [])]
    useRepoStore().path = '/repos/b'
    await flushPromises()
    retries.forEach((r) => r())
    await flushPromises()
    expect(api[call]).toHaveBeenCalledTimes(1)
    expect(useToast().items.value.map((t) => t.description).join()).toContain('/repos/a')
  })

  it('a new action has no Retry unless it asks for one', async () => {
    const { run } = useAction(async () => {})
    await run('new', () => Promise.reject(boom), () => '')
    expect(lastOp().retry).toBeUndefined()
    await useOpsStore().track({ kind: 'other', label: 'bare' }, () => Promise.reject(boom)).catch(() => {})
    expect(lastOp().retry).toBeUndefined()
  })
})

describe('a failed forced switch asks again', () => {
  const view = async () => {
    fails('branchSwitch', 'branchShow')
    const w = mount(BranchesView, { attachTo: document.body })
    await flushPromises()
    const vm = w.vm as unknown as { doSwitch(n: string): Promise<void>; forceSwitch(): Promise<void>; openDetails(n: string): void }
    await vm.doSwitch('dev')
    await flushPromises()
    return { w, vm }
  }

  it('offers "Switch anyway…" again, not a plain Retry', async () => {
    const { w, vm } = await view()
    await vm.forceSwitch()
    await flushPromises()
    const banner = w.find('.banner')
    expect(banner.text()).toContain('Switch anyway…')
    expect(banner.text()).not.toContain('Retry')
    await banner.findAll('button').find((b) => b.text() === 'Switch anyway…')!.trigger('click')
    await flushPromises()
    expect(api.branchSwitch).toHaveBeenCalledTimes(2)
  })

  it('does not offer it for a failure of something else (details)', async () => {
    const { w, vm } = await view()
    vm.openDetails('dev')
    await flushPromises()
    expect(w.find('.banner').text()).not.toContain('Switch anyway')
  })
})

describe('actions that replace files ask again', () => {
  it.each([
    ['discard all', { kind: 'reset', mode: 'hard', rev: 'HEAD' }],
    ['discard files', { kind: 'discard', files: [{ path: 'a.psd', size: 1, isNew: false }] }],
    ['put an old file back', { kind: 'restore', rev: 'abc1234', path: 'a.psd' }],
    ['undo a version', { kind: 'revert', rev: 'abc1234', summary: 's' }],
    ['move the branch back', { kind: 'reset', mode: 'soft', rev: 'abc1234' }],
  ] as const)('%s', async (_, pending) => {
    fails('resetHard', 'reset', 'restore', 'restoreFile', 'revert')
    const undo = useUndoStore()
    undo.ask(pending as never)
    await undo.confirm()
    const calls = () => ['resetHard', 'reset', 'restore', 'restoreFile', 'revert'].reduce((n, k) => n + api[k]!.mock.calls.length, 0)
    const before = calls()
    for (const o of useOpsStore().ops) expect(o.retry).toBeUndefined()
    // The button that fixes the error (such as a missing name) opens the question again.
    undo.retry!()
    await flushPromises()
    expect(undo.open).toBe(true)
    expect(calls()).toBe(before)
  })
})

describe('a Retry repeats what was first asked', () => {
  it('send: the same options, not the form as it is now', async () => {
    fails('push')
    const s = useSyncStore()
    s.form.push.tags = true
    await s.run('push')
    s.form.push.tags = false
    s.form.push.all = true
    s.retry!()
    await flushPromises()
    expect(api.push!.mock.calls[1]![4]).toEqual({ tags: true })
  })

  it('lock: the remote chosen at the start', async () => {
    fails('lockCreate')
    const l = useLocksStore()
    l.remote = 'one'
    await l.lock('a.psd')
    l.remote = 'two'
    lastOp().retry!()
    await flushPromises()
    expect(api.lockCreate!.mock.calls[1]![3]).toBe('one')
  })

  it('save a version: the same message, and a new draft is kept', async () => {
    api.commit = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({})
    const c = useChangesStore()
    c.message = 'first'
    await c.commit()
    c.message = 'next one'
    lastOp().retry!()
    await flushPromises()
    expect(api.commit.mock.calls[1]![1]).toBe('first')
    expect(c.message).toBe('next one')
  })

  it('not on another branch of the same repository', async () => {
    fails('push')
    await useSyncStore().run('push')
    useRepoStore().status = { ...status, branch: { name: 'dev' } } as never
    lastOp().retry!()
    await flushPromises()
    expect(api.push).toHaveBeenCalledTimes(1)
  })
})

describe('a Retry finishes the job, not just the call', () => {
  /** `call` fails once, then succeeds with `result`; then press the Retry the person has. */
  async function failThenRetry(call: string, result: unknown, act: () => unknown) {
    api[call] = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue(result)
    await act()
    await flushPromises()
    lastOp().retry!()
    await flushPromises()
  }

  it.each([
    ['banner', true],
    ['Activity', false],
  ])('finish a merge, from the %s', async (_, fromBanner) => {
    api.mergeControl = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({ status: 'merged', conflicts: [] })
    const m = useMergeStore()
    m.apply({ status: 'conflict', conflicts: ['a.psd'] } as never, 'dev', null)
    await m.continue()
    if (fromBanner) m.retry!()
    else lastOp().retry!()
    await flushPromises()
    expect(m.active).toBe(false)
    expect(m.conflicts).toEqual([])
  })

  it('finish an undo', async () => {
    const u = useUndoStore()
    u.revertConflicts = ['a.psd']
    await failThenRetry('revertControl', { status: 'committed', conflicts: [] }, () => u.revertControl('continue'))
    expect(u.revertConflicts).toEqual([])
  })

  it('integrity check', async () => {
    const m = useMaintenanceStore()
    await failThenRetry('fsck', { healthy: true, objects_checked: 1 }, () => m.runFsck())
    expect(m.fsck?.report.healthy).toBe(true)
  })

  it('verify', async () => {
    const m = useMaintenanceStore()
    await failThenRetry('verify', { healthy: true }, () => m.runVerify())
    expect(m.verify?.report).toEqual({ healthy: true })
  })

  it('clean-up preview', async () => {
    const m = useMaintenanceStore()
    await failThenRetry('gc', { errors: [], objects_deleted: 3 }, () => m.runGc(true, false))
    expect(m.gc?.preview).toBe(true)
  })

  it('clone opens the repository', async () => {
    openPath.mockClear()
    const w = mount(CloneDialog, { props: { open: true } })
    const vm = w.vm as unknown as { url: string; dest: string; submit(): Promise<void> }
    vm.url = 'https://x/repos/a'
    vm.dest = '/repos/c'
    await failThenRetry('clone', {}, () => vm.submit())
    expect(openPath).toHaveBeenCalledWith('/repos/c')
    expect(w.emitted('update:open')?.at(-1)).toEqual([false])
  })

  it('include: the same choices, not the ones ticked by then', async () => {
    api.add = vi.fn().mockRejectedValue(boom)
    const c = useChangesStore()
    await c.stageAll()
    c.addOpts.force = true
    lastOp().retry!()
    await flushPromises()
    expect(api.add!.mock.calls[1]![2]).toMatchObject({ force: false })
  })
})

describe('Retry of "create branch and switch"', () => {
  async function createAndSwitch() {
    const w = mount(BranchesView, { attachTo: document.body })
    await flushPromises()
    const vm = w.vm as unknown as { newName: string; create(thenSwitch: boolean): Promise<void> }
    vm.newName = 'x'
    await vm.create(true)
    await flushPromises()
    return w
  }

  it.each(['banner', 'Activity'])('create failed: the %s Retry creates, then switches', async (from) => {
    api.branchCreate = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({})
    api.branchSwitch = vi.fn().mockResolvedValue({})
    await createAndSwitch()
    if (from === 'banner') useBranchesStore().retry!()
    else lastOp().retry!()
    await flushPromises()
    expect(api.branchCreate).toHaveBeenCalledTimes(2)
    expect(api.branchSwitch!.mock.calls.map((c) => [c[1], c[3]])).toEqual([['x', undefined]])
  })

  it('switch failed: only the plain switch is repeated, and the question is offered', async () => {
    api.branchCreate = vi.fn().mockResolvedValue({})
    fails('branchSwitch')
    const w = await createAndSwitch()
    expect(w.find('.banner').text()).toContain('Switch anyway…')
    lastOp().retry!()
    await flushPromises()
    expect(api.branchCreate).toHaveBeenCalledTimes(1)
    expect(api.branchSwitch!.mock.calls.map((c) => [c[1], c[3]])).toEqual([['x', undefined], ['x', undefined]])
  })
})

describe('a Retry does what the view would have done', () => {
  const press = async () => {
    lastOp().retry!()
    await flushPromises()
  }

  it('clone: a double press starts one clone', async () => {
    api.clone = vi.fn().mockRejectedValueOnce(boom).mockReturnValue(new Promise(() => {}))
    const w = mount(CloneDialog, { props: { open: true } })
    const vm = w.vm as unknown as { url: string; dest: string; submit(): Promise<void> }
    vm.url = 'https://x/repos/a'
    vm.dest = '/repos/c'
    await vm.submit()
    const retry = lastOp().retry!
    retry()
    retry()
    await flushPromises()
    expect(api.clone).toHaveBeenCalledTimes(2)
  })

  it('switch and copy: no Retry that would only switch', async () => {
    fails('branchSwitch')
    const h = useHistoryStore()
    h.commits = [{ oid: 'abc1234', parents: [], message: 'm', author: 'a', timestamp: 0 }] as never
    h.selectedOid = 'abc1234'
    const w = mount(CommitDetail, { shallow: true })
    const vm = w.vm as unknown as { clashOn: string; switchAndCopy(): Promise<void> }
    vm.clashOn = 'dev'
    await vm.switchAndCopy()
    expect(api.branchSwitch).toHaveBeenCalled()
    expect(lastOp().retry).toBeUndefined()
  })

  it('get branches from the server: the list is refreshed', async () => {
    api.fetch = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({})
    const w = mount(BranchesView)
    await flushPromises()
    await (w.vm as unknown as { getFromServer(): Promise<void> }).getFromServer()
    await flushPromises()
    api.branchList!.mockClear()
    await press()
    expect(api.branchList).toHaveBeenCalled()
  })

  it('create a tag: the filled form is cleared', async () => {
    api.tagCreate = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({})
    const w = mount(TagsStashView, { shallow: true })
    const vm = w.vm as unknown as { tagName: string; doTag(c: boolean): Promise<void> }
    vm.tagName = 'v1'
    await vm.doTag(false)
    await press()
    expect(api.tagCreate).toHaveBeenCalledTimes(2)
    expect(vm.tagName).toBe('')
  })

  it('create a tag: a draft typed since is kept', async () => {
    api.tagCreate = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({})
    const w = mount(TagsStashView, { shallow: true })
    const vm = w.vm as unknown as { tagName: string; doTag(c: boolean): Promise<void> }
    vm.tagName = 'v1'
    await vm.doTag(false)
    vm.tagName = 'v2'
    await press()
    expect(api.tagCreate).toHaveBeenCalledTimes(2)
    expect(vm.tagName).toBe('v2')
  })

  it('add a server address: the dialog closes', async () => {
    api.remoteAdd = vi.fn().mockRejectedValueOnce(boom).mockResolvedValue({ remotes: [] })
    const w = mount(SyncView, { shallow: true, global: { plugins: [router] } })
    await flushPromises()
    const vm = w.vm as unknown as { addOpen: boolean; name: string; url: string; add(): Promise<void> }
    vm.addOpen = true
    vm.name = 'origin'
    vm.url = 'https://x/repos/a'
    await vm.add()
    await press()
    expect(api.remoteAdd).toHaveBeenCalledTimes(2)
    expect(vm.addOpen).toBe(false)
  })
})

describe('adding a server address whose first fetch failed', () => {
  it('Retry only fetches when the address was kept', async () => {
    api.remoteAdd = vi.fn().mockRejectedValue(boom)
    api.fetch = vi.fn().mockResolvedValue({})
    const kept = { name: 'origin', url: 'https://x/repos/a' }
    api.remoteList = vi.fn().mockResolvedValue({ remotes: [kept] })
    const sync = useSyncStore()
    await sync.addRemote(kept.name, kept.url, { fetch: true })
    sync.retry!()
    await flushPromises()
    expect(api.remoteAdd).toHaveBeenCalledTimes(1)
    expect(api.fetch).toHaveBeenCalledTimes(1)
    expect(api.fetch!.mock.calls[0]!.slice(0, 2)).toEqual(['/repos/a', 'origin'])
    expect(sync.actionError).toBeNull()
  })

  it('Retry adds again when the address was not kept', async () => {
    api.remoteAdd = vi.fn().mockRejectedValue(boom)
    const sync = useSyncStore()
    await sync.addRemote('origin', 'https://x/repos/a', { fetch: true })
    sync.retry!()
    await flushPromises()
    expect(api.remoteAdd).toHaveBeenCalledTimes(2)
  })
})

describe('the Reset button of a setting', () => {
  it('is named by the label, not the config key', () => {
    const w = mount(SettingRow, { props: { spec: { type: 'string', secret: false, default: null } as never, fullKey: 'performance.upload_concurrency', label: 'Files sent at once', value: '4', busy: false } })
    expect(w.findAll('button').at(-1)!.attributes('aria-label')).toBe('Reset Files sent at once')
  })
})
