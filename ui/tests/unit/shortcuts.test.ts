// #222: the keyboard shortcuts are discoverable. One list in hubs.ts drives
// both App.vue's key handler and what the Sidebar and Settings show.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h } from 'vue'
import { mount } from '@vue/test-utils'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))
vi.mock('vue-router', () => ({
  useRoute: () => ({ path: '/files/all', params: {}, meta: {} }),
  useRouter: () => ({ push: vi.fn() }),
  RouterLink: defineComponent({
    props: { to: { type: String, required: true } },
    setup: (p, { slots, attrs }) => () => h('a', { ...attrs, href: p.to }, slots.default?.()),
  }),
}))

import { HUBS, SHORTCUTS, WORK_HUBS, hubForKey, hubShortcut } from '@/shell/hubs'
import Sidebar from '@/shell/Sidebar.vue'
import ShortcutsCard from '@/views/settings/ShortcutsCard.vue'

beforeEach(() => setActivePinia(createPinia()))

describe('#222 keyboard shortcuts are shown', () => {
  it('each sidebar destination shows its shortcut, outside the accessible name', () => {
    const w = mount(Sidebar, { global: { stubs: { DropdownMenu: true, CloneDialog: true, CreateDialog: true } } })
    const links = w.findAll('a.item')
    expect(links).toHaveLength(WORK_HUBS.length + 1)
    for (const hub of HUBS) {
      const a = links.find((l) => l.find('.lbl').text() === hub.label)!
      const keys = hubShortcut(hub)
      expect(a.attributes('title')).toBe(`${hub.label} (${keys})`)
      const k = a.find('.key')
      expect(k.text()).toBe(keys)
      expect(k.attributes('aria-hidden')).toBe('true')
    }
    expect(hubShortcut(HUBS.find((x) => x.id === 'settings')!)).toBe('Ctrl+,')
  })

  it('the key handler and the shown list agree', () => {
    WORK_HUBS.forEach((hub, i) => expect(hubForKey(String(i + 1))).toBe(hub))
    expect(hubForKey(',')!.id).toBe('settings')
    expect(hubForKey('9')).toBeUndefined()
    for (const hub of HUBS) expect(SHORTCUTS.some((s) => s.keys === hubShortcut(hub))).toBe(true)
    const app = readFileSync(join(__dirname, '../../src/App.vue'), 'utf8')
    expect(app).toMatch(/hubForKey\(e\.key\)/)
  })

  it('Settings lists every shortcut', () => {
    const w = mount(ShortcutsCard)
    for (const s of SHORTCUTS) expect(w.text()).toContain(s.action)
    expect(w.findAll('kbd').length).toBeGreaterThanOrEqual(SHORTCUTS.length)
    const view = readFileSync(join(__dirname, '../../src/views/SettingsView.vue'), 'utf8')
    expect(view).toMatch(/<ShortcutsCard/)
  })
})
