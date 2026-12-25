// #223: a single changed file can be discarded from its own row (button or
// the Delete key), through the same confirm dialog as Discard selected.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'

vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api: { repoStatus: vi.fn().mockResolvedValue(null) } }))
// jsdom has no layout, so the virtual list would draw no rows: draw them all.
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
vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))

import ChangesView from '@/views/ChangesView.vue'
import { useRepoStore } from '@/stores/repo'
import { useUndoStore } from '@/stores/undo'

beforeEach(() => setActivePinia(createPinia()))

async function view() {
  const repo = useRepoStore()
  repo.path = '/r'
  repo.status = {
    branch: { name: 'main' },
    staged: [],
    modified: ['edited.psd', 'other.psd'],
    untracked: ['new.txt'],
    deleted: [],
  } as never
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/', component: ChangesView }] })
  const w = mount(ChangesView, { attachTo: document.body, global: { plugins: [router] } })
  await flushPromises()
  return w
}

describe('#223 Discard on a file row', () => {
  it('the row button asks to discard that one file', async () => {
    const w = await view()
    const btn = w.find('button[aria-label="Discard changes to edited.psd…"]')
    expect(btn.exists()).toBe(true)
    await btn.trigger('click')
    expect(useUndoStore().pending).toEqual({ kind: 'discard', files: [{ path: 'edited.psd', size: null, isNew: false }] })
    w.unmount()
  })

  it('a new file is named as one that will be deleted', async () => {
    const w = await view()
    await w.find('button[aria-label="Discard changes to new.txt…"]').trigger('click')
    expect(useUndoStore().pending).toEqual({ kind: 'discard', files: [{ path: 'new.txt', size: null, isNew: true }] })
    w.unmount()
  })

  it('the Delete key on the current file row asks too', async () => {
    const w = await view()
    const tree = w.find('[role="tree"]')
    await tree.trigger('keydown', { key: 'ArrowDown' })
    await tree.trigger('keydown', { key: 'Delete' })
    const p = useUndoStore().pending as { kind: string; files: { path: string }[] } | null
    expect(p?.kind).toBe('discard')
    expect(p?.files).toHaveLength(1)
    w.unmount()
  })
})
