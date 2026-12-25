// UX wording checks for the v0.9 design-review issues (#195, #198, #199, #204, #206).
// The app's words live in its source; these read it so a later edit cannot
// quietly bring an old word back.
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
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

describe('#198 one word for each idea: include/exclude, repository', () => {
  // Every app file the person reads text from. Left out: generated API types, the
  // dev-only kit, and the GCS "Project" field (a cloud provider's own term).
  const root = join(__dirname, '../../src')
  const all = (dir: string): string[] =>
    readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
      e.isDirectory() ? all(join(dir, e.name)) : /\.(vue|ts)$/.test(e.name) ? [join(dir, e.name)] : [],
    )
  const files = all(root)
    .map((f) => relative(root, f).replace(/\\/g, '/'))
    .filter((f) => !f.startsWith('api/generated/') && !f.startsWith('kit/') && f !== 'views/server/StorageFields.vue')
  // The words a person reads: string literals (also inside attribute bindings),
  // template strings and text between tags, with comments, ${...} fills and
  // code-like snippets set aside. CLI flag chips (flag="--...") may keep git words.
  const shown = (raw: string) => {
    const text = raw.replace(/<!--[\s\S]*?-->/g, '').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '')
    const found = [
      ...(text.match(/`[^`]*`/g) ?? []),
      ...(text.replace(/`[^`]*`/g, '').match(/'[^'\n]*'|"[^"\n]*"/g) ?? []),
      ...(text.match(/>[^<>{}]+</g) ?? []).map((t) => t.replace(/\s+/g, ' ')),
    ]
    return found
      .filter((t) => !/^["']?--/.test(t))
      .map((t) => t.replace(/\$\{[^}]*\}/g, ''))
      .filter((t) => /[A-Za-z]{2,} [A-Za-z]{2,}/.test(t) && !/\?\.|&&|\|\||===|=>|\bconst\b|\breturn\b/.test(t))
  }
  it.each(files)('%s says include/exclude, not stage/unstage', (f) => {
    expect(shown(src(f)).filter((t) => /\b(stage|staged|staging|unstage|unstaged|unstaging)\b/i.test(t))).toEqual([])
  })
  it.each(files)('%s says repository, not project', (f) => {
    expect(shown(src(f)).filter((t) => /\bprojects?\b/i.test(t))).toEqual([])
  })
})

describe('#206 locking is one click from the file, with the saved name', () => {
  const view = src('views/LocksView.vue')
  it('the Locks page has no typed-path form and no free-text "Lock as"', () => {
    expect(view).not.toContain('label="File path"')
    expect(view).not.toContain('Lock as')
    expect(view).not.toContain('--owner')
    expect(view).not.toMatch(/>\s*Lock a file\s*</)
  })
  it('the inspector locks the selected file without asking for a name', () => {
    expect(src('shell/inspector/InspectorLock.vue')).toContain('@click="locks.lock(file.path)">Lock this file</Button>')
  })
})

describe('#204 Save a version is what is included, a message and Save', () => {
  const dock = src('views/changes/SaveDock.vue')
  it('the dock has no More options and none of the commit flags', () => {
    expect(dock).not.toContain('MoreOptions')
    expect(dock).not.toContain('commit-more')
    for (const flag of ['--file', '--all', '--include', '--author', '--date', '--allow-empty', '--signoff', '--dry-run']) expect(dock).not.toContain(`flag="${flag}"`)
    expect(dock).not.toContain('commitForm')
  })
  it('it still has the included count, the message and the Save button', () => {
    expect(dock).toContain('data-testid="include-count"')
    expect(dock).toContain('label="Message"')
    expect(dock).toContain('>Save version</Button>')
  })
})
