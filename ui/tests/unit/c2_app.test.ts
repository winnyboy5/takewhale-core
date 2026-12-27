// P2 batch C2: H9 (a row says whether it is included), Skip asks first, the
// "Remove access" question, and a stopped automatic clean-up is shown.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { enableAutoUnmount, flushPromises, mount, shallowMount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'

const hooks = vi.hoisted(() => ({ cleanup: undefined as undefined | ((f: unknown) => void) }))

vi.mock('@/api', async (orig) => {
  const known: Record<string, unknown> = {
    onRepoChanged: vi.fn().mockResolvedValue(() => {}),
    onCleanupFailed: vi.fn((cb: (f: unknown) => void) => {
      hooks.cleanup = cb
      return Promise.resolve(() => {})
    }),
  }
  // Anything else a store asks for on the way answers with nothing.
  const api = new Proxy(known, { get: (t, k: string) => (t[k] ??= vi.fn().mockResolvedValue({})) })
  return { ...(await orig<typeof import('@/api')>()), api }
})

// No layout in tests, so the virtual list would draw no rows: draw them all.
vi.mock('@tanstack/vue-virtual', async () => {
  const { computed } = await import('vue')
  return {
    useVirtualizer: (opts: { value: { count: number } }) =>
      computed(() => ({
        getVirtualItems: () => Array.from({ length: opts.value.count }, (_, i) => ({ index: i, start: i * 36, size: 36, key: i })),
        getTotalSize: () => opts.value.count * 36,
        scrollToIndex: () => {},
      })),
  }
})

import App from '@/App.vue'
import AlertDialog from '@/components/AlertDialog.vue'
import { useToast } from '@/components/useToast'
import { buildTree, flattenTree } from '@/lib/fileTree'
import { plainError } from '@/lib/errorText'
import { useRebaseStore } from '@/stores/advanced'
import { useRepoStore } from '@/stores/repo'
import SequencerPanel from '@/views/advanced/SequencerPanel.vue'
import FileList from '@/views/changes/FileList.vue'
import AccessTab from '@/views/server/AccessTab.vue'

enableAutoUnmount(afterEach)
beforeEach(() => setActivePinia(createPinia()))

describe('H9 the file tree says what is included', () => {
  const rows = flattenTree(
    buildTree([
      { path: 'art/in.psd', status: 'modified', included: true },
      { path: 'art/out.psd', status: 'modified' },
      { path: 'same.txt', status: null },
    ]),
    new Set(),
  )
  const list = (checks?: 'all' | 'files') => mount(FileList, { props: { rows, selected: new Set<string>(), group: 'g', label: 'Files', checks } }).findAll('[role=treeitem]')

  it('each row with a tick box carries its state', () => {
    const all = list('all')
    for (const row of all) expect(row.attributes('aria-checked')).toBe(row.get('[role=checkbox]').attributes('aria-checked'))
    // The folder holds one included and one excluded file.
    expect(all.map((r) => r.attributes('aria-checked')).sort()).toEqual(['false', 'false', 'mixed', 'true'])
  })

  it('a row without a tick box says nothing', () => {
    expect(list().map((r) => r.attributes('aria-checked'))).toEqual([undefined, undefined, undefined, undefined])
    for (const row of list('files')) expect(row.attributes('aria-checked') !== undefined).toBe(row.find('[role=checkbox]').exists())
  })
})

describe('Skip this version asks first', () => {
  it('does nothing until the question is answered', async () => {
    const seq = useRebaseStore()
    seq.active = true
    const control = vi.spyOn(seq, 'control').mockResolvedValue(true)
    const w = mount(SequencerPanel, { props: { kind: 'rebase' as const }, attachTo: document.body })
    await w.findAll('button').find((b) => b.text() === 'Skip this version')!.trigger('click')
    await flushPromises()
    expect(control).not.toHaveBeenCalled()
    const dialog = document.querySelector('[role=alertdialog]')!
    ;[...dialog.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Skip this version')!.click()
    await flushPromises()
    expect(control).toHaveBeenCalledWith('skip')
  })
})

describe('Remove access', () => {
  it('says what happens when the last person is removed', () => {
    const w = shallowMount(AccessTab)
    const said = w.findComponent(AlertDialog).props('description')
    expect(said).toContain('If no one is left, only admins can open it.')
  })
})

describe('a stopped automatic clean-up', () => {
  async function started() {
    const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:p(.*)*', component: { template: '<div />' }, meta: { chrome: 'none' } }] })
    void router.push('/')
    await router.isReady()
    for (const t of [...useToast().items.value]) useToast().dismiss(t.id)
    shallowMount(App, { global: { plugins: [router] } })
    await flushPromises()
    return router
  }
  const failed = { repo: 'C:\\work\\film', code: 'error', message: 'cannot read .takewhale/index' }

  it('is shown with the way to Maintenance', async () => {
    const router = await started()
    useRepoStore().path = failed.repo
    hooks.cleanup!(failed)
    const [shown] = useToast().items.value
    expect(shown).toMatchObject({ kind: 'error', title: 'Automatic clean-up stopped', description: 'film: cannot read .takewhale/index' })
    expect(shown!.action!.label).toBe('Open Maintenance')
    shown!.action!.run()
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/settings/maintenance')
  })

  it('does not open the Maintenance page of another project', async () => {
    const router = await started()
    useRepoStore().path = 'C:\\work\\other'
    hooks.cleanup!(failed)
    useToast().items.value[0]!.action!.run()
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/')
    expect(useToast().items.value.at(-1)!.title).toContain('Open film first')
  })
})

describe('new error texts', () => {
  it('an account made but not saved offers no Retry, which would register again', () => {
    expect(plainError('account_created_not_saved', '')).toMatchObject({ retry: false, text: expect.stringMatching(/account was created.*Sign in/) })
  })
  it('a busy repository can be retried', () => {
    expect(plainError('project_busy', 'project busy')).toMatchObject({ retry: true, text: expect.stringContaining('Another Takewhale command') })
  })
})
