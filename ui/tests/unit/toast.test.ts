// #231: one toast duration, and a toast that needs a reply (an error or one
// with an action button) stays until it is dismissed (WCAG 2.2.1).
import { describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { STICKY, TOAST_MS, toastDuration } from '@/components/useToast'

describe('#231 toast timing', () => {
  it('plain toasts close after TOAST_MS; errors and toasts with an action stay', () => {
    expect(TOAST_MS).toBe(5000)
    expect(toastDuration({ kind: 'success' })).toBe(TOAST_MS)
    expect(toastDuration({ kind: 'info' })).toBe(TOAST_MS)
    expect(toastDuration({ kind: 'error' })).toBe(STICKY)
    expect(toastDuration({ kind: 'success', action: { label: 'Undo', run: () => {} } })).toBe(STICKY)
  })
  it('Toast.vue uses the one constant for the provider and every toast', () => {
    const vue = readFileSync(join(__dirname, '../../src/components/Toast.vue'), 'utf8')
    expect(vue).toMatch(/<ToastProvider :duration="TOAST_MS"/)
    expect(vue).toMatch(/:duration="toastDuration\(t\)"/)
    expect(vue).not.toMatch(/6000|5000/)
  })
})
