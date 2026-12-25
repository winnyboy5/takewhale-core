// #221: Get latest and Send/Publish say why they are off, stay in the tab
// order (aria-disabled, not disabled), and a click while off does nothing.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { enableAutoUnmount, mount } from '@vue/test-utils'
import { BAR_DELAY_MS, useOpsStore } from '@/stores/ops'
import { useRepoStore } from '@/stores/repo'
import { useServerStore } from '@/stores/server'
import { useSyncStore } from '@/stores/sync'
import HubActions from '@/shell/HubActions.vue'

vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))
vi.mock('vue-router', () => ({ useRouter: () => ({ push: vi.fn() }), useRoute: () => ({ path: '/' }) }))

// A failed test must not leave its ids in the document for the next one.
enableAutoUnmount(afterEach)
beforeEach(() => setActivePinia(createPinia()))

function setup(path: string, remotes: unknown[], loaded = true) {
  const repo = useRepoStore()
  repo.path = path
  repo.status = { branch: { name: 'main', detached: false, upstream: null } } as never
  const sync = useSyncStore()
  vi.spyOn(sync, 'refresh').mockResolvedValue(undefined as never)
  const run = vi.spyOn(sync, 'run').mockResolvedValue(true as never)
  const publish = vi.spyOn(sync, 'publish').mockResolvedValue(true)
  sync.remotes = remotes as never
  sync.loaded = loaded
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
  })

  it('with no repository open, the reason says so', () => {
    const { w } = setup('', [])
    expect(reasonOf(w, /Get latest/)).toBe('Open a repository first.')
  })

  it('with a server, the buttons are on and carry no reason', async () => {
    const { w, run } = setup('/a', [{ name: 'origin', url: 'http://x/r', push_url: null }])
    const pull = w.findAll('button').find((x) => /Get latest/.test(x.text()))!
    expect(pull.attributes('aria-disabled')).toBeUndefined()
    expect(pull.attributes('aria-describedby')).toBeUndefined()
    await pull.trigger('click')
    expect(run).toHaveBeenCalledWith('pull')
  })
})

describe('#221 visible hint and every off reason', () => {
  const origin = [{ name: 'origin', url: 'http://x/r', push_url: null }]
  const hint = (w: ReturnType<typeof mount>) => w.find('.why')

  it.each([
    ['no repository', '', [], 'Open a repository first'],
    ['no remote', '/a', [], 'Add a remote first'],
  ])('%s: a short hint is shown, hidden from screen readers (they get the description)', (_n, path, remotes, text) => {
    const { w } = setup(path, remotes)
    expect(hint(w).text()).toBe(text)
    expect(hint(w).attributes('aria-hidden')).toBe('true')
  })

  type Sync = ReturnType<typeof useSyncStore>
  it.each([
    ['editing a remote', (s: Sync) => void (s.editing = true), 'Changing the remote…'],
    ['checking the remote', (s: Sync) => void (s.preflighting = true), 'Checking the remote…'],
    ['the start prompt is open', (s: Sync) => void ((s.preflighting = true), (useServerStore().startPrompt = { name: 'local', verb: 'get' })), 'Waiting for the server'],
    ['the server is starting', (s: Sync) => void ((s.preflighting = true), (useServerStore().starting = true)), 'Server is starting'],
    ['a running sync beats editing', (s: Sync) => void ((useOpsStore().ops = [{ id: 't1', kind: 'pull', status: 'running' }] as never), (s.editing = true)), 'Busy: wait for the current step to finish.'],
    ['editing beats a starting server', (s: Sync) => void ((s.editing = true), (useServerStore().starting = true)), 'Changing the remote…'],
  ])('%s: its own reason, and the click does nothing', async (_n, set, why) => {
    const { w, run } = setup('/a', origin)
    set(useSyncStore())
    await w.vm.$nextTick()
    expect(reasonOf(w, /Get latest/)).toBe(why)
    // A running transfer already shows in the activity pill, so no visible hint for it.
    // "Checking the remote…" waits before it shows (next test).
    expect(hint(w).exists() ? hint(w).text() : '').toBe(/^(Busy|Checking)/.test(why) ? '' : why)
    await w.findAll('button')[0]!.trigger('click')
    expect(run).not.toHaveBeenCalled()
  })

  it('a quick check of the remote shows no hint; the description and click guard are immediate', async () => {
    vi.useFakeTimers()
    try {
      const { w, run } = setup('/a', origin)
      useSyncStore().preflighting = true
      await w.vm.$nextTick()
      expect(reasonOf(w, /Get latest/)).toBe('Checking the remote…')
      await w.findAll('button')[0]!.trigger('click')
      expect(run).not.toHaveBeenCalled()
      vi.advanceTimersByTime(BAR_DELAY_MS - 1)
      await w.vm.$nextTick()
      expect(hint(w).exists()).toBe(false)
      vi.advanceTimersByTime(1)
      await w.vm.$nextTick()
      expect(hint(w).text()).toBe('Checking the remote…')
    } finally {
      vi.useRealTimers()
    }
  })

  it('a second check right after a short one waits its own full time before the hint shows', async () => {
    vi.useFakeTimers()
    try {
      const { w } = setup('/a', origin)
      const check = async (on: boolean, ms = 0) => {
        useSyncStore().preflighting = on
        await w.vm.$nextTick()
        vi.advanceTimersByTime(ms)
        await w.vm.$nextTick()
      }
      await check(true, BAR_DELAY_MS / 2)
      await check(false)
      await check(true, BAR_DELAY_MS - 1)
      expect(hint(w).exists()).toBe(false)
    } finally {
      vi.useRealTimers()
    }
  })

  it('while the remotes load: it says so to screen readers, with no visible hint', async () => {
    const { w, run } = setup('/a', [], false)
    expect(reasonOf(w, /Get latest/)).toBe('Reading the remotes…')
    expect(hint(w).exists()).toBe(false)
    await w.findAll('button')[0]!.trigger('click')
    expect(run).not.toHaveBeenCalled()
  })

  it('when the remotes could not be read: it says that, not "add a remote"', async () => {
    const { w, run } = setup('/a', [], false)
    useSyncStore().error = { code: 'error', message: 'boom' } as never
    await w.vm.$nextTick()
    expect(reasonOf(w, /Get latest/)).toBe('Could not read the remotes')
    expect(hint(w).text()).toBe('Could not read the remotes')
    await w.findAll('button')[0]!.trigger('click')
    expect(run).not.toHaveBeenCalled()
  })

  it('deleting on the remote with no branch named: only Send is held back, with a hint', async () => {
    const { w, run } = setup('/a', origin)
    useSyncStore().form.push.delete = true
    await w.vm.$nextTick()
    expect(hint(w).text()).toBe('Name branches to delete')
    expect(reasonOf(w, /Publish branch/)).toBe('Name the branch to delete on the Sync page first.')
    expect(w.findAll('button')[0]!.attributes('aria-disabled')).toBeUndefined()
    await w.findAll('button')[1]!.trigger('click')
    expect(run).not.toHaveBeenCalled()
  })

  it('ready: no hint', () => {
    const { w } = setup('/a', origin)
    expect(hint(w).exists()).toBe(false)
  })
})
