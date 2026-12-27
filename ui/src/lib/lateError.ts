// #225: a field's error waits until the user pauses typing (or submits), so
// it does not appear on the first keystroke; it clears at once when fixed.
import { onScopeDispose, ref, watch, type Ref } from 'vue'

export const LATE_MS = 400

export function lateError(error: Ref<string | undefined>) {
  const shown = ref<string | undefined>()
  let timer: ReturnType<typeof setTimeout> | undefined
  const stop = () => clearTimeout(timer)
  watch(error, (e) => {
    stop()
    if (!e) shown.value = undefined
    else if (shown.value) shown.value = e
    else timer = setTimeout(() => (shown.value = error.value), LATE_MS)
  })
  onScopeDispose(stop)
  /** Show the current error now (on submit). */
  const now = () => {
    stop()
    shown.value = error.value
  }
  /** Hide it again (the form was reopened); an error still in the field comes back after the pause. */
  const reset = () => {
    stop()
    shown.value = undefined
    if (error.value) timer = setTimeout(() => (shown.value = error.value), LATE_MS)
  }
  return { shown, now, reset }
}

/** The first missing step, as a sentence for the hint beside a disabled button. */
export function missingHint(steps: [done: boolean, hint: string][]): string {
  return steps.find(([done]) => !done)?.[1] ?? ''
}
