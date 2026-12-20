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

describe('#199 each page heading is the label of the tab that opens it', () => {
  // Every hub section's view, with the label hubs.ts gives its tab.
  const hubs = src('shell/hubs.ts')
  const tabs: Array<[string, string]> = [
    ['BranchesView.vue', 'Branches'],
    ['HistoryView.vue', 'Versions'],
    ['CompareView.vue', 'Compare'],
    ['MergeView.vue', 'Merge'],
    ['SyncView.vue', 'Sync'],
    ['LocksView.vue', 'Locks'],
    ['RemoteView.vue', 'Remote files'],
    ['ServerView.vue', 'Server'],
    ['SettingsView.vue', 'General'],
    ['StorageView.vue', 'Storage'],
    ['MaintenanceView.vue', 'Maintenance'],
    ['SecurityView.vue', 'Security'],
    ['AdvancedView.vue', 'Advanced tools'],
  ]
  it.each(tabs)('%s is headed "%s", its tab label', (file, label) => {
    expect(hubs).toContain(`label: '${label}'`)
    expect(src(`views/${file}`)).toContain(`<h2 class="pt sr-only">${label}</h2>`)
  })
  it('Tags and Stash show only their own heading inside the hubs', () => {
    const ts = src('views/TagsStashView.vue')
    // The joint heading belongs to the standalone page only.
    expect(ts).toContain(`<h2 v-if="!props.only" class="pt">Tags &amp; Stash</h2>`)
    expect(ts).toMatch(/<h2 id="tags-h"[^>]*>Tags<\/h2>/)
    expect(ts).toMatch(/<h2 id="stash-h"[^>]*>Stash<\/h2>/)
  })
})
