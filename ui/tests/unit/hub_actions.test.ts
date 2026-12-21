// #221: Get latest and Send/Publish say why they are off, stay in the tab
// order (aria-disabled, not disabled), and a click while off does nothing.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { mount } from '@vue/test-utils'
import { useRepoStore } from '@/stores/repo'
import { useSyncStore } from '@/stores/sync'
import HubActions from '@/shell/HubActions.vue'

vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))
vi.mock('vue-router', () => ({ useRouter: () => ({ push: vi.fn() }), useRoute: () => ({ path: '/' }) }))

beforeEach(() => setActivePinia(createPinia()))

function setup(path: string, remotes: unknown[]) {
  const repo = useRepoStore()
  repo.path = path
  repo.status = { branch: { name: 'main', detached: false, upstream: null } } as never
  const sync = useSyncStore()
  vi.spyOn(sync, 'refresh').mockResolvedValue(undefined as never)
  const run = vi.spyOn(sync, 'run').mockResolvedValue(true as never)
  const publish = vi.spyOn(sync, 'publish').mockResolvedValue(true)
  sync.remotes = remotes as never
  sync.loaded = true
  const w = mount(HubActions, { attachTo: document.body, global: { stubs: { ServerChip: true } } })
  return { w, run, publish }
}

function reasonOf(w: ReturnType<typeof mount>, label: RegExp): string {
  const b = w.findAll('button').find((x) => label.test(x.text()))!
  expect(b.attributes('disabled'), 'stays focusable').toBeUndefined()
  expect(b.attributes('aria-disabled')).toBe('true')
  const id = b.attributes('aria-describedby')!
  return document.getElementById(id)!.textContent!.trim()
}

describe('#221 sync buttons say why they are off', () => {
  it('with no remote, both buttons name the missing step and do nothing', async () => {
    const { w, run, publish } = setup('/a', [])
    expect(reasonOf(w, /Get latest/)).toBe('Add a remote first: use Publish… next to these buttons.')
    expect(reasonOf(w, /Publish branch/)).toBe('Add a remote first: use Publish… next to these buttons.')
    for (const b of w.findAll('button')) await b.trigger('click')
    expect(run).not.toHaveBeenCalled()
    expect(publish).not.toHaveBeenCalled()
    w.unmount()
  })

  it('with no repository open, the reason says so', () => {
    const { w } = setup('', [])
    expect(reasonOf(w, /Get latest/)).toBe('Open a repository first.')
    w.unmount()
  })

  it('with a server, the buttons are on and carry no reason', async () => {
    const { w, run } = setup('/a', [{ name: 'origin', url: 'http://x/r', push_url: null }])
    const pull = w.findAll('button').find((x) => /Get latest/.test(x.text()))!
    expect(pull.attributes('aria-disabled')).toBeUndefined()
    expect(pull.attributes('aria-describedby')).toBeUndefined()
    await pull.trigger('click')
    expect(run).toHaveBeenCalledWith('pull')
    w.unmount()
  })
})
