import { readonly, shallowRef } from 'vue'

export type ToastKind = 'success' | 'warning' | 'error' | 'info'
export interface ToastItem {
  id: number
  kind: ToastKind
  title: string
  description?: string
  /** One button that runs this and closes the toast. */
  action?: { label: string; run: () => void; undo?: boolean }
}

const MAX_VISIBLE = 3

/** #231: how long a plain toast stays, for every toast and the provider. */
export const TOAST_MS = 5000
/** Never closes by itself (the largest timer a browser accepts). */
export const STICKY = 2 ** 31 - 1
/** Errors and toasts with an action wait for the person: they stay until dismissed. */
export const toastDuration = (t: Pick<ToastItem, 'kind' | 'action'>) => (t.kind === 'error' || t.action ? STICKY : TOAST_MS)
const items =shallowRef<ToastItem[]>([])
let next = 1

export function useToast() {
  function push(t: Omit<ToastItem, 'id' | 'kind'> & { kind?: ToastKind }): number {
    const id = next++
    const next3 = [...items.value, { kind: 'info' as ToastKind, ...t, id }]
    // Cap the visible stack at 3: drop the oldest that is not an error first.
    while (next3.length > MAX_VISIBLE) next3.splice(Math.max(0, next3.findIndex((x) => x.kind !== 'error')), 1)
    items.value = next3
    return id
  }
  function dismiss(id: number) {
    items.value = items.value.filter((t) => t.id !== id)
  }
  /** #231: drop every Undo offer (something has moved on). */
  function dismissUndo() {
    items.value = items.value.filter((t) => !t.action?.undo)
  }
  return { items: readonly(items), push, dismiss, dismissUndo }
}
