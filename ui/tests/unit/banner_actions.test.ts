// #231: every error banner (Sync, Locks, Branches) offers a way on: the
// error's own action when there is one, else Retry of what just failed.
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const api = vi.hoisted(() => ({ lockUnlock: vi.fn(), lockList: vi.fn().mockResolvedValue({ locks: [] }), lockCreate: vi.fn() }))
vi.mock('@/api', async (orig) => ({ ...(await orig<typeof import('@/api')>()), api }))
vi.mock('@/router', () => ({ router: { push: vi.fn(), currentRoute: { value: { path: '/' } } } }))
import { bannerAction, errorAction } from '@/lib/errorActions'
import { useLocksStore } from '@/stores/locks'
import { useRepoStore } from '@/stores/repo'

beforeEach(() => setActivePinia(createPinia()))
const src = (p: string) => readFileSync(join(__dirname, '../../src', p), 'utf8')

describe('#231 error banners offer Retry or an action', () => {
  it('falls back to Retry when the error has no action of its own', () => {
    const run = vi.fn()
    const a = bannerAction('network', run)!
    expect(a.label).toBe(errorAction('network', run)?.label ?? 'Retry')
    const plain = bannerAction('some_unknown_code', run)!
    expect(plain.label).toBe('Retry')
    plain.run()
    expect(run).toHaveBeenCalled()
    expect(bannerAction('some_unknown_code', undefined)).toBeUndefined()
  })

  it('the Sync, Locks and Branches banners use it', () => {
    for (const v of ['views/SyncView.vue', 'views/LocksView.vue', 'views/BranchesView.vue']) {
      const s = src(v)
      expect(s, v).toMatch(/bannerAction\(/)
      const banner = s.slice(s.indexOf('class="banner" role="alert"'), s.indexOf('</div>', s.indexOf('class="banner" role="alert"')))
      expect(banner, v).toMatch(/@click="bannerAct\.run"/)
    }
    expect(src('stores/branches.ts')).toMatch(/retry\.value = /)
  })

  it('Retry repeats the action that failed, set only when it fails', async () => {
    useRepoStore().path = '/r'
    const locks = useLocksStore()
    api.lockUnlock.mockRejectedValueOnce(new Error('server down'))
    const l = { lock_id: 'L1', path: 'hero.psd' } as never
    expect(await locks.unlock(l, false)).toBe(false)
    expect(locks.retry).toBeTypeOf('function')
    api.lockUnlock.mockResolvedValueOnce({})
    locks.retry!()
    await vi.waitFor(() => expect(api.lockUnlock).toHaveBeenCalledTimes(2))
    expect(api.lockUnlock.mock.calls[1]!.slice(1, 3)).toEqual(['L1', false])
  })
})
