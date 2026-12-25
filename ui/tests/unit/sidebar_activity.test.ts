// #229: the sidebar's Activity entry reads as a button: it has an icon and,
// while jobs run, a count, which its accessible name says too.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'

vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))
vi.mock('vue-router', () => ({
  useRoute: () => ({ path: '/files/all', params: {}, meta: {} }),
  useRouter: () => ({ push: vi.fn() }),
  RouterLink: defineComponent({
    props: { to: { type: String, required: true } },
    setup: (p, { slots, attrs }) => () => h('a', { ...attrs, href: p.to }, slots.default?.()),
  }),
}))

import Sidebar from '@/shell/Sidebar.vue'
import { useOpsStore } from '@/stores/ops'

beforeEach(() => setActivePinia(createPinia()))

const stubs = { DropdownMenu: true, CloneDialog: true, CreateDialog: true }

describe('#229 the Activity entry', () => {
  it('has an icon and no count when nothing runs', () => {
    const w = mount(Sidebar, { global: { stubs } })
    const b = w.get('button.act')
    expect(b.find('svg').exists()).toBe(true)
    expect(b.find('.badge').exists()).toBe(false)
    expect(b.attributes('aria-label')).toBe('Activity')
  })

  it('shows how many jobs are running, in the badge and the name', async () => {
    const w = mount(Sidebar, { global: { stubs } })
    useOpsStore().ops = [
      { id: 'a', status: 'running' },
      { id: 'b', status: 'running' },
      { id: 'c', status: 'done' },
    ] as never
    await nextTick()
    const b = w.get('button.act')
    expect(b.get('.badge').text()).toBe('2')
    expect(b.get('.badge').attributes('aria-hidden')).toBe('true')
    expect(b.attributes('aria-label')).toBe('Activity, 2 running')
  })
})
