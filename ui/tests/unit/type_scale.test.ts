// #228: body text is 14px in the default (comfortable) density; compact
// keeps the denser 13px scale. Small controls stay at 28px (WCAG 2.2: 24px).
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const tokens = readFileSync(join(__dirname, '../../src/styles/tokens.css'), 'utf8')
const block = (sel: string) => {
  const a = tokens.indexOf(sel)
  expect(a, sel).toBeGreaterThan(-1)
  return tokens.slice(a, tokens.indexOf('}', a))
}
const val = (body: string, name: string) => body.match(new RegExp(`${name}:\\s*([^;]+);`))?.[1]?.trim()

describe('#228 type scale by density', () => {
  it('comfortable: small text 14px, body 15px', () => {
    const root = block(':root {')
    expect(val(root, '--fs-sm')).toBe('14px')
    expect(val(root, '--fs-md')).toBe('15px')
    expect(val(root, '--control-h-sm')).toBe('28px')
  })
  it('compact: the denser 13px / 14px scale', () => {
    const c = block(':root[data-density="compact"] {')
    expect(val(c, '--fs-sm')).toBe('13px')
    expect(val(c, '--fs-md')).toBe('14px')
  })
})
