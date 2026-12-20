// UX wording checks for the v0.9 design-review issues (#195, #198, #199, #204, #206).
// The app's words live in its source; these read it so a later edit cannot
// quietly bring an old word back.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const src = (p: string) => readFileSync(join(__dirname, '../../src', p), 'utf8')

describe('#195 the sidebar encryption buttons are not read as file locks', () => {
  const side = src('shell/Sidebar.vue')
  it('names the encryption in both buttons', () => {
    expect(side).toContain('>Lock encryption</button>')
    expect(side).toContain('>Unlock with passphrase…</button>')
    expect(side).toContain('aria-label="Lock this repository\'s encryption"')
    expect(side).toContain('aria-label="Unlock this repository\'s encryption"')
  })
  it('keeps a bare Lock or Unlock out of the sidebar', () => {
    expect(side).not.toMatch(/>Lock<\/button>|>Unlock…<\/button>/)
  })
})
