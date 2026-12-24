import { defineStore } from 'pinia'
import { ref, shallowRef, watch } from 'vue'
import {
  api,
  toApiError,
  type ApiError,
  type StashEntryReport,
  type StashRestore,
  type TagOptions,
  type TagReport,
  type TagShowReport,
  type TagVerifyReport,
} from '@/api'
import { partly } from '@/lib/errorText'
import { ProgressJoin } from '@/lib/staging'
import { batchPaths } from './changes'
import { stillOpen } from '@/lib/sameRepo'
import { useAction } from './action'
import { useHistoryStore } from './history'
import { useRepoStore } from './repo'

/** What the tag detail dialog shows: the tag's own data and, once asked, its signature check. */
export interface TagDetail {
  name: string
  show: TagShowReport | null
  verify: TagVerifyReport | null
  /** Why the signature check failed (an invalid signature is an error, not a report). */
  verifyError: ApiError | null
  error: ApiError | null
  loading: boolean
}

/** Tags and the stash. */
export const useTagsStashStore = defineStore('tagsStash', () => {
  const repo = useRepoStore()
  const history = useHistoryStore()

  const tags = shallowRef<TagReport[]>([])
  const stashes = shallowRef<StashEntryReport[]>([])
  const tagsLoaded = ref(false)
  const stashLoaded = ref(false)
  const loading = ref(false)
  const tagsError = ref<ApiError | null>(null)
  const stashError = ref<ApiError | null>(null)
  /** A glob that narrows the tag list (`tag list PATTERN`); empty shows every tag. */
  const filter = ref('')
  const detail = shallowRef<TagDetail | null>(null)
  let token = 0

  async function refresh() {
    if (!repo.path) return
    const mine = ++token
    const root = repo.path
    loading.value = true
    tagsError.value = null
    stashError.value = null
    await Promise.all([
      api.tagList(root, filter.value.trim() || null).then(
        (r) => {
          if (mine !== token) return
          tags.value = r.tags
          tagsLoaded.value = true
        },
        (e) => {
          if (mine === token) tagsError.value = toApiError(e)
        },
      ),
      api.stashList(root).then(
        (r) => {
          if (mine !== token) return
          stashes.value = r.stashes
          stashLoaded.value = true
        },
        (e) => {
          if (mine === token) stashError.value = toApiError(e)
        },
      ),
    ])
    if (mine === token) loading.value = false
  }

  const { busy, error: actionError, running, retry, run } = useAction(async () => {
    // The version pills come from the history refs, so a tag change must refresh them too.
    if (history.loaded) void history.refreshRefs()
    await refresh()
  })

  /** `done`: what the view does once the tag exists; here so that a Retry does it too. */
  const createTag = (name: string, options: TagOptions = {}, done?: () => void) =>
    run(
      `Create tag ${name}`,
      (root) =>
        api.tagCreate(root, name, { ...options, message: options.message?.trim() || null }).then((r) => {
          done?.()
          return r
        }),
      () => (options.force ? `Replaced tag ${name}` : options.commit ? `Tagged ${name}` : `Tagged the latest version ${name}`),
      undefined,
      !options.force,
    )
  const deleteTag = (name: string) =>
    run(`Delete tag ${name}`, (root) => api.tagDelete(root, name), (r) => (r.missing.length ? 'Tag was already gone' : `Deleted tag ${name}`))

  async function showTag(name: string) {
    const root = repo.path
    if (!root) return
    const d: TagDetail = { name, show: null, verify: null, verifyError: null, error: null, loading: true }
    detail.value = d
    try {
      d.show = await api.tagShow(root, name)
    } catch (e) {
      d.error = toApiError(e)
    }
    d.loading = false
    if (stillOpen(root) && detail.value?.name === name) detail.value = { ...d }
  }
  async function verifyTag() {
    const root = repo.path
    const d = detail.value
    if (!root || !d) return
    detail.value = { ...d, verify: null, verifyError: null, loading: true }
    let next: TagDetail
    try {
      next = { ...d, verify: await api.tagVerify(root, d.name), verifyError: null, loading: false }
    } catch (e) {
      next = { ...d, verify: null, verifyError: toApiError(e), loading: false }
    }
    if (stillOpen(root) && detail.value?.name === d.name) detail.value = next
  }
  const closeTag = () => (detail.value = null)

  /** `paths` empty = everything that changed; otherwise only those files ("Shelve selected files"). */
  const save = (message: string, includeUntracked: boolean, paths: string[] = []) =>
    run(
      paths.length ? 'Shelve selected files' : 'Stash changes',
      async (root, report) => {
        const text = message.trim()
        // Only paths too long for one command line go in several calls, and so become several stashes.
        const batches = paths.length ? batchPaths(paths, Infinity) : [paths]
        const join = new ProgressJoin()
        let done = 0
        // Files the reports name: a picked file that stayed behind is not among them.
        let taken = 0
        const made: string[] = []
        let result!: Awaited<ReturnType<typeof api.stashSave>>
        for (const [i, batch] of batches.entries()) {
          const name = batches.length > 1 ? `${text || 'Selected files'} (${i + 1} of ${batches.length})` : text || null
          try {
            const r = await api.stashSave(root, name, includeUntracked, batch, (p) => report(join.map(p)))
            if (r.oid) made.push(`"${text.slice(0, 40) || 'Selected files'} (${i + 1} of ${batches.length})"`)
            if (!i || r.oid) result = r
            taken += r.paths?.length ?? batch.length
          } catch (e) {
            if (!made.length) throw e
            const names = made.length > 1 ? `${made[0]} to ${made.at(-1)}` : made[0]
            throw partly(`Already set aside: ${names} (${done} of ${paths.length} files). The rest was not.`, toApiError(e))
          }
          join.next()
          done += batch.length
        }
        return { ...result, made: made.length, taken, left: paths.length - taken }
      },
      (r) => {
        const left = r.left > 0 ? `. ${r.left} ${r.left === 1 ? 'file was not set aside and stays where it is' : 'files were not set aside and stay where they are'}` : ''
        if (!r.oid) return `Nothing to stash${left}`
        if (r.made > 1) return `Set aside in ${r.made} parts; restore all ${r.made} to get everything back${left}`
        return (paths.length ? `Set aside ${r.taken} file${r.taken === 1 ? '' : 's'}` : 'Changes set aside') + left
      },
    )
  const apply = (i: number, opts: StashRestore = {}) =>
    run(`Apply stash ${i}`, (root, report) => api.stashApply(root, i, opts, report), (r) => `Applied to ${r.files_updated ?? 0} files`)
  const pop = (i: number, opts: StashRestore = {}) =>
    run(`Pop stash ${i}`, (root, report) => api.stashPop(root, i, opts, report), (r) => `Applied to ${r.files_updated ?? 0} files and removed`)
  const drop = (i: number) => run(`Drop stash ${i}`, (root) => api.stashDrop(root, i), () => 'Stash removed')
  const clear = () => run('Clear all stashes', (root) => api.stashClear(root), () => 'All stashes removed')

  /** One entry's own details (`stash show`). */
  async function showStash(i: number): Promise<StashEntryReport | null> {
    const root = repo.path
    if (!root) return null
    try {
      return (await api.stashShow(root, i)).stashes[0] ?? null
    } catch (e) {
      if (stillOpen(root)) actionError.value = toApiError(e)
      return null
    }
  }

  watch(
    () => repo.path,
    () => {
      token++
      tags.value = []
      stashes.value = []
      tagsLoaded.value = false
      stashLoaded.value = false
      tagsError.value = null
      stashError.value = null
      actionError.value = null
      filter.value = ''
      detail.value = null
    },
  )

  return {
    tags, stashes, tagsLoaded, stashLoaded, loading, tagsError, stashError, filter, detail, actionError, retry, busy, running,
    refresh, createTag, deleteTag, showTag, verifyTag, closeTag, save, apply, pop, drop, clear, showStash,
  }
})
