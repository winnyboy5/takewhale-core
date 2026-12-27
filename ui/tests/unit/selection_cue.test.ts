// #230: a selected row has a cue at 3:1 or more, not only a fill that is
// 1.3:1 against the surface: a 3px --accent bar on its left edge.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const src = (p: string) => readFileSync(join(__dirname, '../../src', p), 'utf8')
const tokens = src('styles/tokens.css')

function theme(selector: string): Record<string, string> {
  const start = tokens.indexOf(selector)
  const body = tokens.slice(start, tokens.indexOf('}', start))
  const out: Record<string, string> = {}
  for (const m of body.matchAll(/(--[\w-]+):\s*(#[0-9A-Fa-f]{6})/g)) out[m[1]!] = m[2]!
  return out
}
function lum(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4
  }) as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const ratio = (a: string, b: string) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p) as [number, number]
  return (x + 0.05) / (y + 0.05)
}

// Each list's "selected" rule, as written in its component.
const RULES: [string, string][] = [
  ['components/FileRow.vue', '.row.selected'],
  ['components/SideList.vue', ".it[aria-current='page']"],
  ['shell/HubView.vue', ".it[aria-current='page']"],
  ['views/changes/FileList.vue', '.dir.selected'],
  ['views/CompareView.vue', '.file.sel'],
  ['views/HistoryView.vue', '.item.sel'],
  ['views/BranchesView.vue', '.row.cur'],
  ['views/RemoteView.vue', '.row.sel'],
]

describe('#230 selected rows have a 3:1 cue', () => {
  for (const [file, sel] of RULES) {
    it(`${file} ${sel} draws the selection bar`, () => {
      const css = src(file)
      const at = css.indexOf(`\n${sel} {`)
      expect(at, `${sel} rule in ${file}`).toBeGreaterThan(-1)
      const body = css.slice(at, css.indexOf('}', at))
      expect(body).toMatch(/box-shadow:\s*var\(--sel-bar\)/)
      // Keyboard focus keeps both the bar and the focus halo.
      expect(css).toContain(`${sel}:focus-visible {\n  box-shadow: var(--sel-bar), var(--focus-halo);`)
    })
  }

  for (const [name, sel] of [
    ['light', ':root {'],
    ['dark', ':root[data-theme="dark"] {'],
  ] as const) {
    it(`the bar is 3:1 or more against the fill and the surface (${name})`, () => {
      const t = theme(sel)
      expect(tokens).toMatch(/--sel-bar:\s*inset 3px 0 0 var\(--accent\)/)
      expect(ratio(t['--accent']!, t['--accent-soft']!)).toBeGreaterThanOrEqual(3)
      expect(ratio(t['--accent']!, t['--surface']!)).toBeGreaterThanOrEqual(3)
    })
  }
})
