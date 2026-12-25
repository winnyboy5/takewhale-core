// G16 siblings: no place may say there is nothing to lose while a file could not be read.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'

vi.mock('@/api', async (orig) => ({
  ...(await orig<typeof import('@/api')>()),
  api: { tagList: vi.fn().mockResolvedValue({ tags: [] }), stashList: vi.fn().mockResolvedValue({ stashes: [] }) },
}))
vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))

import { api } from '@/api'
import { useToast } from '@/components/useToast'
import { useTagsStashStore } from '@/stores/tagsStash'
import CommitDetail from '@/views/history/CommitDetail.vue'
import UndoDialogs from '@/views/history/UndoDialogs.vue'
import TagsStashView from '@/views/TagsStashView.vue'
import { useHistoryStore } from '@/stores/history'
import { useRepoStore } from '@/stores/repo'
import { useUndoStore } from '@/stores/undo'

enableAutoUnmount(afterEach)
beforeEach(() => setActivePinia(createPinia()))

function status(unreadable?: string[], modified: string[] = [], extra: object = {}) {
  const repo = useRepoStore()
  repo.path = '/r'
  repo.status = {
    root: '/r',
    branch: { name: 'main' },
    staged: [],
    modified,
    deleted: [],
    untracked: [],
    unresolved: [],
    summary: { staged: 0, modified: modified.length, deleted: 0, untracked: 0 },
    unreadable,
    ...extra,
  } as never
}
const text = () => document.body.textContent!.replace(/\s+/g, ' ')

async function hardReset() {
  mount(UndoDialogs, { attachTo: document.body })
  useUndoStore().ask({ kind: 'reset', mode: 'hard', rev: 'HEAD' })
  await flushPromises()
}

describe('discard everything', () => {
  it('a file that could not be read may be lost, never "nothing to lose"', async () => {
    status(['a.psd'])
    await hardReset()
    expect(text()).toContain('1 file could not be read. Changes in that file may be lost.')
    expect(text()).not.toContain('no unsaved changes')
  })

  it('says it next to the counted changes too', async () => {
    status(['a.psd', 'b.psd'], ['c.psd'])
    await hardReset()
    expect(text()).toContain('1 file with unsaved changes will be lost.')
    expect(text()).toContain('2 files could not be read. Changes in those files may be lost.')
  })

  it('all read: as before', async () => {
    status()
    await hardReset()
    expect(text()).toContain('You have no unsaved changes to lose.')
    expect(text()).not.toContain('could not be read')
  })
})

it('abandoning a stopped undo says it too', async () => {
  status(['a.psd'], [], { operation: { kind: 'revert' } })
  const w = mount(UndoDialogs, { attachTo: document.body })
  await flushPromises()
  await w.findAll('button').find((b) => b.text() === 'Abandon undo')!.trigger('click')
  await flushPromises()
  expect(text()).toContain('1 file could not be read. Changes in that file may be lost.')
})

it('set aside does not claim there is nothing to set aside', async () => {
  status(['a.psd'])
  const w = mount(TagsStashView, { props: { only: 'stash' } })
  await flushPromises()
  expect(w.text()).toContain('You have no unsaved changes to set aside. 1 file could not be read. Changes in that file stay where they are and are not set aside.')
})

it('says which stay behind when other files can be set aside', async () => {
  status(['hero.psd'], ['b.txt'])
  const w = mount(TagsStashView, { props: { only: 'stash' } })
  await flushPromises()
  expect(w.findAll('button').find((b) => b.text() === 'Stash my changes')!.attributes('disabled')).toBeUndefined()
  expect(w.text()).toContain('1 file could not be read. Changes in that file stay where they are and are not set aside.')
})

it('counts what was set aside from the report, not from the selection', async () => {
  status(['c.psd'], ['a.psd', 'b.psd', 'c.psd'])
  ;(api as unknown as Record<string, unknown>).stashSave = vi.fn().mockResolvedValue({ oid: 'aa', paths: ['a.psd', 'b.psd'] })
  await useTagsStashStore().save('', true, ['a.psd', 'b.psd', 'c.psd'])
  const said = JSON.stringify(useToast().items)
  expect(said).toContain('Set aside 2 files. 1 file was not set aside and stays where it is')
  expect(said).not.toContain('Set aside 3')
})

it.each([
  [['a.psd'], 'nothing is lost. 1 file could not be read, so the switch will be refused until that file can be read.'],
  [undefined, 'the switch is refused and nothing is lost.'],
])('switching branch with unreadable %j', async (unreadable, said) => {
  status(unreadable)
  const history = useHistoryStore()
  history.commits = [{ oid: 'o0', parents: [], author: { name: 'M', email: 'm@x' }, time: 1, summary: 's', message: 's' }]
  history.selectedOid = 'o0'
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/', component: CommitDetail }] })
  const w = mount(CommitDetail, { attachTo: document.body, global: { plugins: [router] } })
  await flushPromises()
  ;(w.vm as unknown as { askSwitch: (n: string) => void }).askSwitch('other')
  await flushPromises()
  expect(text()).toContain(said)
  expect(text()).not.toContain('may be lost')
})
