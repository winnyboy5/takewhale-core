// #225: forms do not shout on the first keystroke, say what is missing when
// the main button is off, and the clone dialog stays up while it runs.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick, ref } from 'vue'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { lateError, LATE_MS } from '@/lib/lateError'
import { missingHint } from '@/lib/lateError'

beforeEach(() => {
  setActivePinia(createPinia())
  vi.useFakeTimers()
})
afterEach(() => vi.useRealTimers())

describe('#225 late validation', () => {
  it('an error shows only after a pause, or at once on submit, and clears at once', async () => {
    const err = ref<string | undefined>()
    const late = lateError(err)
    err.value = 'Use an http(s) address'
    await nextTick()
    expect(late.shown.value).toBeUndefined()
    vi.advanceTimersByTime(LATE_MS - 1)
    expect(late.shown.value).toBeUndefined()
    vi.advanceTimersByTime(1)
    expect(late.shown.value).toBe('Use an http(s) address')
    err.value = undefined
    await nextTick()
    expect(late.shown.value).toBeUndefined()
    err.value = 'again'
    await nextTick()
    late.now()
    expect(late.shown.value).toBe('again')
    // Reopening the form hides it, and an error still in the field returns after the pause.
    late.reset()
    expect(late.shown.value).toBeUndefined()
    vi.advanceTimersByTime(LATE_MS)
    expect(late.shown.value).toBe('again')
  })

  it('the hint names the first missing field', () => {
    expect(missingHint([[false, 'Enter the repository address.'], [false, 'Choose a folder to save into.']])).toBe('Enter the repository address.')
    expect(missingHint([[true, 'x'], [false, 'Choose a folder to save into.']])).toBe('Choose a folder to save into.')
    expect(missingHint([[true, 'x'], [true, 'y']])).toBe('')
  })

  it('Clone and Add remote use them, and the clone dialog cannot be closed while running', () => {
    const clone = readFileSync(join(__dirname, '../../src/views/welcome/CloneDialog.vue'), 'utf8')
    expect(clone).toMatch(/:dismissable="!running"/)
    expect(clone).toMatch(/:typed-error="urlLate\.shown\.value"|:typed-error="urlLate\.shown"/)
    expect(clone).toMatch(/:aria-describedby="why \? 'clone-why'/)
    const sync = readFileSync(join(__dirname, '../../src/views/SyncView.vue'), 'utf8')
    expect(sync).toMatch(/:typed-error="addUrlLate\.shown/)
    expect(sync).toMatch(/:aria-describedby="addWhy \? 'add-why'/)
  })
})
