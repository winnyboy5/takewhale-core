// #231: the success toast of a save or a branch switch offers Undo. A wrong Undo
// loses or misplaces work, so it must act only while nothing has moved on.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { watch } from 'vue'

const api = vi.hoisted(() => ({
  repoStatus: vi.fn(),
  allowRepo: vi.fn().mockResolvedValue(null),
  lastRepoSet: vi.fn().mockResolvedValue(null),
  commit: vi.fn(),
  reset: vi.fn(),
  log: vi.fn(),
  branchList: vi.fn(),
  branchSwitch: vi.fn(),
  push: vi.fn(),
}))
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))
vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))

import { useToast } from '@/components/useToast'
import { markPendingPublish } from '@/lib/servers'
import { useBranchesStore } from '@/stores/branches'
import { useChangesStore } from '@/stores/changes'
import { useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useSyncStore } from '@/stores/sync'

/** The pretend repository the mocked calls read and move. */
let git: {
  current: string | null
  tips: Record<string, string>
  detached: string
  parents: Record<string, string[]>
  remote: Record<string, string>
  upstream: boolean
  ahead: number | null
}
const head = () => (git.current ? git.tips[git.current] : git.detached)

const status = () => ({
  root: '/r',
  branch: { name: git.current, detached: !git.current, detached_oid: git.current ? null : git.detached, has_commits: !!head(), upstream: null },
  staged: [{ path: 'a.psd', status: 'added' }],
  modified: [],
  deleted: [],
  untracked: [],
  ignored: [],
  media: [],
  summary: {},
  operation: null,
  unresolved: [],
})

const { items, dismiss } = useToast()
const undoToast = () => items.value.find((t) => t.action?.label === 'Undo')
const titles = () => items.value.map((t) => `${t.kind}: ${t.description ?? ''}`)
/** Like the toast's button: run the action, then close the toast. */
function click(t = undoToast()!) {
  t.action!.run()
  dismiss(t.id)
}
const settle = () => new Promise((r) => setTimeout(r, 0))

beforeEach(() => {
  setActivePinia(createPinia())
  localStorage.clear()
  for (const t of [...items.value]) dismiss(t.id)
  vi.clearAllMocks()
  git = { current: 'main', tips: { main: 'c1', dev: 'd1' }, detached: '', parents: { c1: ['c0'], d1: ['c0'] }, remote: {}, upstream: false, ahead: null }
  api.repoStatus.mockImplementation(async () => status())
  api.log.mockImplementation(async () => ({ commits: head() ? [{ oid: head(), parents: git.parents[head()!] ?? [] }] : [], refs: [] }))
  api.branchList.mockImplementation(async (_r: string, remote?: boolean) => ({
    current: git.current,
    branches: remote
      ? Object.entries(git.remote).map(([name, oid]) => ({ name, oid, remote: true }))
      : Object.entries(git.tips)
          .filter(([, oid]) => oid)
          .map(([name, oid]) => ({ name, oid, remote: false, upstream: git.upstream ? `origin/${name}` : null, ahead: git.ahead })),
  }))
  let n = 1
  api.commit.mockImplementation(async () => {
    const oid = `c${++n}`
    git.parents[oid] = head() ? [head()!] : []
    if (git.current) git.tips[git.current] = oid
    else git.detached = oid
    return { oid, branch: git.current, summary: 'x' }
  })
  api.reset.mockImplementation(async (_r: string, rev: string) => {
    if (git.current) git.tips[git.current] = rev
    else git.detached = rev
    return {}
  })
  api.branchSwitch.mockImplementation(async (_r: string, name: string) => {
    git.current = name in git.tips ? name : null
    if (!git.current) git.detached = name
    return {}
  })
  api.push.mockResolvedValue({ results: [] })
})

async function open() {
  const repo = useRepoStore()
  repo.path = '/r'
  await repo.refresh()
  return repo
}
async function save() {
  const changes = useChangesStore()
  changes.message = 'Grade pass'
  await changes.commit()
}

describe('Undo after saving a version', () => {
  it('moves back to the version before, keeping the files included', async () => {
    await open()
    await save()
    click()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalledWith('/r', 'c1', 'soft'))
    await settle()
    expect(undoToast()).toBeUndefined()
  })

  it('works on a detached HEAD', async () => {
    git.current = null
    git.detached = 'c1'
    await open()
    await save()
    click()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalledWith('/r', 'c1', 'soft'))
  })

  it('is not offered for the first version', async () => {
    git.tips.main = ''
    await open()
    await save()
    expect(items.value.some((t) => t.kind === 'success')).toBe(true)
    expect(undoToast()).toBeUndefined()
  })

  it('is not offered when saving also publishes', async () => {
    await open()
    markPendingPublish('/r')
    // Every state of the stack: the publish that follows would remove an offer before the end.
    let offered = false
    const stop = watch(items, () => (offered ||= !!undoToast()), { flush: 'sync' })
    await save()
    stop()
    expect(items.value.some((t) => t.kind === 'success')).toBe(true)
    expect(offered).toBe(false)
  })

  it('disappears once a send starts, and its old button does nothing', async () => {
    await open()
    await save()
    const old = undoToast()!
    await useSyncStore().run('push')
    expect(undoToast()).toBeUndefined()
    click(old)
    await settle()
    expect(api.reset).not.toHaveBeenCalled()
  })

  it.each([
    ['the branch is level with its upstream', () => ((git.upstream = true), (git.ahead = 0))],
    ['the upstream has no tracking branch, so what was sent is unknown', () => (git.upstream = true)],
    ['a remote branch is at the version', () => (git.remote['origin/x'] = head()!)],
    ['HEAD moved outside the app', () => (git.tips.main = 'zzz')],
    ['another branch at the same version is checked out', () => ((git.tips.other = head()!), (git.current = 'other'))],
    ['the version has a second parent', () => (git.parents[head()!] = ['c1', 'd1'])],
  ])('refuses when %s', async (_why, move) => {
    await open()
    await save()
    move()
    click()
    await vi.waitFor(() => expect(useToast().items.value.map((t) => t.description)).toContain('Nothing was undone: the repository has changed, or this version may already have been sent.'))
    expect(api.reset).not.toHaveBeenCalled()
  })

  it('a newer version replaces it; the old button does nothing', async () => {
    await open()
    await save()
    const old = undoToast()!
    await save()
    expect(items.value.filter((t) => t.action?.label === 'Undo')).toHaveLength(1)
    click(old)
    await settle()
    expect(api.reset).not.toHaveBeenCalled()
    click()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalledWith('/r', 'c2', 'soft'))
  })

  it('disappears when another repository is opened', async () => {
    const repo = await open()
    await save()
    const old = undoToast()!
    api.repoStatus.mockImplementation(async () => ({ ...status(), root: '/other' }))
    await repo.open('/other')
    expect(undoToast()).toBeUndefined()
    click(old)
    await settle()
    expect(api.reset).not.toHaveBeenCalled()
  })

  it('a double click undoes once', async () => {
    await open()
    await save()
    const t = undoToast()!
    t.action!.run()
    t.action!.run()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalled())
    await settle()
    expect(api.reset).toHaveBeenCalledTimes(1)
    expect(titles().join()).not.toContain('Wait for')
  })

  it('waits for a running operation and stays on offer', async () => {
    await open()
    await save()
    const ops = useOpsStore()
    const id = ops.begin({ kind: 'add', label: 'Including 1 file' })
    click()
    await settle()
    expect(api.reset).not.toHaveBeenCalled()
    expect(titles().join()).toContain('Wait for the current operation')
    ops.finish(id)
    click()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalledTimes(1))
  })

  it('a failed undo shows the error, not success, and can be retried', async () => {
    await open()
    await save()
    for (const t of [...items.value].filter((t) => !t.action)) dismiss(t.id)
    api.reset.mockRejectedValueOnce({ code: 'network', message: 'index is locked' })
    click()
    await vi.waitFor(() => expect(titles()).toContain('error: index is locked'))
    expect(items.value.some((t) => t.kind === 'success')).toBe(false)
    useOpsStore().ops.at(-1)!.retry!()
    await vi.waitFor(() => expect(api.reset).toHaveBeenCalledTimes(2))
  })
})

describe('Undo after switching branch', () => {
  it('switches back', async () => {
    await open()
    await useBranchesStore().switchTo('dev')
    click()
    await vi.waitFor(() => expect(git.current).toBe('main'))
    await settle()
    expect(undoToast()).toBeUndefined()
  })

  it('is not offered when the switch started from a detached HEAD', async () => {
    git.current = null
    git.detached = 'c1'
    await open()
    await useBranchesStore().switchTo('dev')
    expect(undoToast()).toBeUndefined()
  })

  it('is not offered when the switch discarded unsaved changes', async () => {
    await open()
    await useBranchesStore().switchTo('dev', { force: true, confirmed: true })
    expect(undoToast()).toBeUndefined()
  })

  it('refuses after the branch gained a version outside the app', async () => {
    await open()
    await useBranchesStore().switchTo('dev')
    git.tips.dev = 'd2'
    click()
    await vi.waitFor(() => expect(titles().join()).toContain('Nothing was undone'))
    expect(api.branchSwitch).toHaveBeenCalledTimes(1)
  })

  it('a new version makes it disappear', async () => {
    await open()
    await useBranchesStore().switchTo('dev')
    const old = undoToast()!
    await save()
    click(old)
    await settle()
    expect(api.branchSwitch).toHaveBeenCalledTimes(1)
  })

  it('a failed switch back shows the error, not success', async () => {
    await open()
    await useBranchesStore().switchTo('dev')
    for (const t of [...items.value].filter((t) => !t.action)) dismiss(t.id)
    api.branchSwitch.mockRejectedValueOnce({ code: 'dirty', message: 'unsaved changes' })
    click()
    await vi.waitFor(() => expect(titles()).toContain('error: unsaved changes'))
    expect(items.value.some((t) => t.kind === 'success')).toBe(false)
    expect(git.current).toBe('dev')
  })
})
