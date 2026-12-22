import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'

const api = vi.hoisted(() => ({}) as Record<string, ReturnType<typeof vi.fn>>)
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))

import BranchesView from '@/views/BranchesView.vue'
import SettingRow from '@/views/settings/SettingRow.vue'
import { useToast } from '@/components/useToast'
import { useBranchesStore } from '@/stores/branches'
import { useLocksStore } from '@/stores/locks'
import { useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useSyncStore } from '@/stores/sync'
import { useTagsStashStore } from '@/stores/tagsStash'
import { useUndoStore } from '@/stores/undo'

enableAutoUnmount(afterEach)
const boom = { code: 'error', message: 'it broke' }
const lastOp = () => useOpsStore().ops.at(-1)!

beforeEach(() => {
  setActivePinia(createPinia())
  for (const t of [...useToast().items.value]) useToast().dismiss(t.id)
  for (const k of Object.keys(api)) delete api[k]
  Object.assign(api, {
    status: vi.fn().mockResolvedValue({}),
    log: vi.fn().mockResolvedValue({ commits: [] }),
    branchList: vi.fn().mockResolvedValue({ current: 'main', branches: [{ name: 'main' }, { name: 'dev' }] }),
    remoteList: vi.fn().mockResolvedValue({ remotes: [] }),
    stashList: vi.fn().mockResolvedValue({ stashes: [] }),
    tagList: vi.fn().mockResolvedValue({ tags: [] }),
    lockList: vi.fn().mockResolvedValue({ locks: [] }),
  })
  useRepoStore().path = '/repos/a'
})

describe('a failed forced switch asks again', () => {
  it('offers "Switch anyway…" and no plain Retry, in the banner and in Activity', async () => {
    api.branchSwitch = vi.fn().mockRejectedValue(boom)
    const w = mount(BranchesView, { attachTo: document.body })
    await flushPromises()
    const branches = useBranchesStore()
    const vm = w.vm as unknown as { doSwitch(n: string): Promise<void>; forceSwitch(): Promise<void> }
    await vm.doSwitch('dev')
    await flushPromises()
    await vm.forceSwitch()
    await flushPromises()
    const banner = w.find('.banner')
    expect(banner.text()).toContain('Switch anyway…')
    expect(banner.text()).not.toContain('Retry')
    expect(lastOp().retry).toBeUndefined()
    expect(branches.retry).toBeUndefined()
    await banner.findAll('button').find((b) => b.text() === 'Switch anyway…')!.trigger('click')
    await flushPromises()
    expect(api.branchSwitch).toHaveBeenCalledTimes(2)
  })
})

describe('actions that throw work away have no Retry', () => {
  it.each([
    ['discard all', { kind: 'reset', mode: 'hard', rev: 'HEAD' }],
    ['discard files', { kind: 'discard', files: [{ path: 'a.psd', size: 1, isNew: false }] }],
    ['put an old file back', { kind: 'restore', rev: 'abc1234', path: 'a.psd' }],
  ] as const)('%s', async (_, pending) => {
    api.resetHard = vi.fn().mockRejectedValue(boom)
    api.restore = vi.fn().mockRejectedValue(boom)
    api.restoreFile = vi.fn().mockRejectedValue(boom)
    const undo = useUndoStore()
    undo.ask(pending as never)
    await undo.confirm()
    expect(lastOp().status).toBe('failed')
    expect(lastOp().retry).toBeUndefined()
    // The button that fixes the error (such as a missing name) opens the question again.
    const calls = () => api.resetHard!.mock.calls.length + api.restore!.mock.calls.length + api.restoreFile!.mock.calls.length
    const before = calls()
    undo.retry!()
    await flushPromises()
    expect(undo.open).toBe(true)
    expect(calls()).toBe(before)
  })

  it('delete branch anyway, stash clear, tag delete, force unlock, send over the server copy', async () => {
    api.branchDelete = vi.fn().mockRejectedValue(boom)
    api.stashClear = vi.fn().mockRejectedValue(boom)
    api.tagDelete = vi.fn().mockRejectedValue(boom)
    api.lockUnlock = vi.fn().mockRejectedValue(boom)
    api.push = vi.fn().mockRejectedValue(boom)
    await useBranchesStore().remove('dev', { force: true, confirmed: true })
    expect(lastOp().retry).toBeUndefined()
    expect(useBranchesStore().retry).toBeUndefined()
    await useTagsStashStore().clear()
    expect(lastOp().retry).toBeUndefined()
    await useTagsStashStore().deleteTag('v1')
    expect(lastOp().retry).toBeUndefined()
    await useLocksStore().unlock({ lock_id: 'L1', path: 'a.psd' } as never, true)
    expect(lastOp().retry).toBeUndefined()
    expect(useLocksStore().retry).toBeUndefined()
    const sync = useSyncStore()
    sync.form.push.delete = true
    await sync.run('push', true)
    expect(api.push).toHaveBeenCalledTimes(1)
    expect(lastOp().retry).toBeUndefined()
    expect(sync.retry).toBeUndefined()
  })
})

describe('a Retry never acts on another repository', () => {
  const told = () => useToast().items.value.map((t) => `${t.title} ${t.description}`).join()

  it.each([
    ['a branch action', 'branchCreate', () => useBranchesStore().create('x'), () => useBranchesStore().retry],
    ['a send', 'push', () => useSyncStore().run('push'), () => useSyncStore().retry],
    ['a lock', 'lockCreate', () => useLocksStore().lock('a.psd'), () => useLocksStore().retry],
  ] as const)('%s', async (_, call, act, banner) => {
    api[call] = vi.fn().mockRejectedValue({ code: 'network', message: 'down' })
    await act()
    const fromActivity = lastOp().retry!
    const fromBanner = banner()!
    useRepoStore().path = '/repos/b'
    await flushPromises()
    // A lock's own Activity Retry stays bound to the repository it started in.
    if (call !== 'lockCreate') fromActivity()
    fromBanner()
    await flushPromises()
    expect(api[call]).toHaveBeenCalledTimes(1)
    expect(told()).toContain('/repos/a')
  })

  it('an ordinary action from Activity', async () => {
    api.stashApply = vi.fn().mockRejectedValue(boom)
    await useTagsStashStore().apply(0, {})
    const retry = lastOp().retry!
    useRepoStore().path = '/repos/b'
    retry()
    await flushPromises()
    expect(api.stashApply).toHaveBeenCalledTimes(1)
    expect(told()).toContain('/repos/a')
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
