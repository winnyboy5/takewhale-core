// G16: files the engine could not read are named in Changes, not silently skipped.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'

vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api: { repoStatus: vi.fn().mockResolvedValue(null) } }))
vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))

import ChangesView from '@/views/ChangesView.vue'
import { useRepoStore } from '@/stores/repo'

beforeEach(() => setActivePinia(createPinia()))

async function view(unreadable?: string[]) {
  const repo = useRepoStore()
  repo.path = '/r'
  repo.status = { branch: { name: 'main' }, staged: [], modified: [], untracked: [], deleted: [], unreadable } as never
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/', component: ChangesView }] })
  const w = mount(ChangesView, { global: { plugins: [router] } })
  await flushPromises()
  return w
}

const notice = '[data-testid="unreadable-files"]'

describe('G16 files that could not be read', () => {
  it('no field, no notice', async () => {
    const w = await view()
    expect(w.find(notice).exists()).toBe(false)
    expect(w.text()).toContain('Everything is saved.')
  })

  it('names one file and does not claim everything is saved', async () => {
    const w = await view(['art/hero.psd'])
    expect(w.find(notice).attributes('role')).toBe('status')
    expect(w.find(notice).text()).toContain('1 file could not be read.')
    expect(w.find(notice).text()).toContain('art/hero.psd')
    expect(w.find(notice).text()).not.toContain('more')
    expect(w.text()).not.toContain('Everything is saved.')
  })

  it('names a few, then counts the rest', async () => {
    const w = await view(['a.psd', 'b.psd', 'c.psd', 'd.psd', 'e.psd'])
    const text = w.find(notice).text()
    expect(text).toContain('5 files could not be read.')
    expect(text).toContain('a.psd, b.psd, c.psd and 2 more')
    expect(text).not.toContain('d.psd')
  })
})
