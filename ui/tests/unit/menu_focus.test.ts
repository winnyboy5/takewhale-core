// #224: a keyboard-highlighted option in Select and DropdownMenu must be
// visible: a ring of 3:1 or more against the highlight fill and the menu
// surface (WCAG 2.4.7 / 1.4.11), in both themes.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const src = (p: string) => readFileSync(join(__dirname, '../../src', p), 'utf8')
const tokens = src('styles/tokens.css')

/** Token values for the light (:root) and explicit dark theme blocks. */
function theme(selector: string): Record<string, string> {
  const start = tokens.indexOf(selector)
  const body = tokens.slice(start, tokens.indexOf('}', start))
  const out: Record<string, string> = {}
  for (const m of body.matchAll(/(--[\w-]+):\s*(#[0-9A-Fa-f]{6})/g)) out[m[1]!] = m[2]!
  return out
}

function lum(hex: string): number {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
  const l = c.map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  const [r, g, b] = l as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const ratio = (a: string, b: string) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p) as [number, number]
  return (x + 0.05) / (y + 0.05)
}

/** The declarations of the highlighted-item rule in a component's CSS. */
function highlightRule(file: string): string {
  const css = src(file)
  const m = css.match(/\[data-highlighted\][^{]*\{([^}]*)\}/)
  expect(m, `${file} has a [data-highlighted] rule`).toBeTruthy()
  return m![1]!
}

describe('#224 highlighted menu options are visible', () => {
  for (const file of ['components/Select.vue', 'components/DropdownMenu.vue']) {
    it(`${file} draws a ring on the highlighted option`, () => {
      const rule = highlightRule(file)
      expect(rule).toMatch(/outline:\s*2px solid var\(--border-strong\)/)
      expect(rule).toMatch(/background:\s*var\(--surface-3\)/)
      // The base item rule no longer strips the outline for every state.
      expect(src(file)).not.toMatch(/\.(item|tw-menu-item)\s*\{[^}]*outline:\s*none/)
    })
  }

  for (const [name, sel] of [
    ['light', ':root {'],
    ['dark', ':root[data-theme="dark"] {'],
  ] as const) {
    it(`the ring is 3:1 or more in the ${name} theme`, () => {
      const t = theme(sel)
      const ring = t['--border-strong']!
      expect(ratio(ring, t['--surface-3']!)).toBeGreaterThanOrEqual(3)
      expect(ratio(ring, t['--surface']!)).toBeGreaterThanOrEqual(3)
    })
  }
})
