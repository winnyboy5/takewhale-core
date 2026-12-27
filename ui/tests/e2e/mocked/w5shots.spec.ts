import { mkdirSync } from 'node:fs'
import { test, type Page } from '@playwright/test'
import { fixture, healthy, mockIpc, RECENT } from './ipc-mock'
import { openSection } from './nav'

// W5 review screenshots: `SHOTS=1 pnpm e2e w5shots`. Skipped in normal runs.
// Output: ui/.impeccable/review/w5-<state>-<w>-<theme>.png. Every state is its own test (fresh page).
test.skip(!process.env.SHOTS, 'screenshots only on demand')

const SIZES = [
  { w: 1440, h: 900 },
  { w: 1024, h: 700 },
]
const URL_ = 'http://127.0.0.1:4100'
const status = (state: string, extra: Record<string, unknown> = {}) => ({
  id: 'a1',
  name: 'Studio',
  state,
  url: state === 'not_set_up' ? null : URL_,
  port: state === 'not_set_up' ? null : 4100,
  pid: state === 'running' ? 4242 : null,
  data_dir: 'C:\\Users\\mira\\AppData\\Roaming\\com.takewhale.desktop\\server',
  log_path: 'server.log',
  lan: false,
  ...extra,
})
const me = (role: string | null) => ({
  action: 'status',
  server: URL_,
  auth_enabled: true,
  logged_in: role !== null,
  credential_tier: 'stored login',
  identity: role ? { username: 'mira', email: 'mira@studio.example', role, grants: [{ repo: 'hero-film', level: 'write' }] } : null,
  removed: null,
})
const op = (extra: Record<string, unknown> = {}) => ({ action: 'x', server: URL_, id: null, name: null, role: null, repo: null, level: null, key: null, permissions: [], keys: [], users: [], note: null, ...extra })
const LOG = `2026-11-04T09:12:01Z INFO takewhale_server: listening on 127.0.0.1:4100\n2026-11-04T09:12:01Z INFO takewhale_server: authentication enabled\n2026-11-04T09:14:22Z INFO request: GET /healthz 200`
const RUN = {
  server_local_list: [status('running')],
  server_local_log: LOG,
  auth_run: me('admin'),
  server_users_list: op({ users: [{ id: 'u1', username: 'mira', role: 'admin' }, { id: 'u2', username: 'ana', role: 'write' }, { id: 'u3', username: 'omar', role: 'read' }] }),
  server_keys_list: op({ keys: [{ id: 'k1', name: 'build machine', created_at: 1793000000 }] }),
  server_repos_list: {
    server: URL_,
    repos: [
      { name: 'hero-film', size_bytes: 4_800_000_000, object_count: 1200, last_modified: Math.floor(Date.now() / 1000) - 7200 },
      { name: 'trailer-cut', size_bytes: 0, object_count: 0, last_modified: 0 },
    ],
  },
}

async function shot(page: Page, name: string, theme: string, w: number) {
  mkdirSync('.impeccable/review', { recursive: true })
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(350)
  await page.screenshot({ path: `.impeccable/review/w5-${name}-${w}-${theme}.png` })
}

async function open(page: Page, commands: Record<string, unknown>, tab?: string, storage?: Record<string, string>) {
  await mockIpc(page, { commands: healthy(commands), storage })
  await openSection(page, 'team/server', 'Server')
  if (tab) await page.getByRole('navigation', { name: 'Server pages' }).getByRole('button', { name: tab }).click()
}

const DISABLED = {
  ...RUN,
  server_users_list: op({ users: [{ id: 'u1', username: 'mira', role: 'admin' }, { id: 'u2', username: 'ana', role: 'write' }, { id: 'u3', username: 'omar', role: 'read', disabled: true }] }),
}
const PICKED = {
  ...RUN,
  server_user_grants: op({ grants: [{ repo: 'trailer-cut', level: 'read' }, { repo: 'hero-film', level: 'write' }] }),
  server_repo_access: op({ access: [{ user_id: 'u2', username: 'ana', level: 'write' }, { user_id: 'u3', username: 'omar', level: 'read' }] }),
}
const REMOTE = { 'tw.servers': JSON.stringify(['https://takewhale.studio.example']), 'tw.server.target': JSON.stringify('https://takewhale.studio.example') }

for (const { w, h } of SIZES) {
  test.describe(`${w}`, () => {
    test.use({ viewport: { width: w, height: h } })
    const cases: [string, Record<string, unknown>, string | undefined, Record<string, string> | undefined, ((p: Page) => Promise<void>)?][] = [
      ['not-set-up', { server_local_list: [] }, undefined, undefined],
      ['setup-dialog', { server_local_list: [] }, undefined, undefined, async (p) => void (await p.getByRole('button', { name: 'New local server…' }).click())],
      ['stopped', { server_local_list: [status('stopped')] }, undefined, undefined],
      ['running', RUN, undefined, undefined],
      ['elsewhere', { ...RUN, server_local_list: [status('elsewhere')] }, undefined, undefined],
      ['remote-overview', { server_local_list: [status('stopped')], auth_run: me('admin') }, undefined, REMOTE],
      ['people', RUN, 'People', undefined],
      ['people-member', { server_local_list: [status('stopped')], auth_run: me('write') }, 'People', REMOTE],
      ['people-down', { server_local_list: [status('stopped')] }, 'People', undefined],
      ['access', RUN, 'Access', undefined],
      ['people-disabled', DISABLED, 'People', undefined],
      ['people-disable-dialog', DISABLED, 'People', undefined, async (p) => { await p.getByRole('button', { name: 'Actions for ana' }).click(); await p.getByRole('menuitem', { name: 'Disable…' }).click() }],
      [
        'access-picked',
        PICKED,
        'Access',
        undefined,
        async (p) => {
          await p.getByRole('combobox', { name: 'Person' }).click()
          await p.getByRole('option', { name: /^ana/ }).click()
          await p.getByRole('combobox', { name: 'Repository' }).click()
          await p.getByRole('option', { name: 'hero-film' }).click()
          await p.getByTestId('current-level').waitFor()
        },
      ],
      ['keys', RUN, 'API keys', undefined],
      ['repos', RUN, 'Repositories', undefined],
      ['repos-delete', RUN, 'Repositories', undefined, async (p) => void (await p.getByRole('button', { name: 'Delete hero-film' }).click())],
    ]
    for (const [name, commands, tab, storage, after] of cases) {
      test(name, async ({ page }, info) => {
        await open(page, commands, tab, storage)
        await after?.(page)
        await shot(page, name, info.project.name, w)
      })
    }
  })
}

// Desktop fixes from the 12-23 review (batch F), at the smallest width.
const REPO = { 'tw.repo': JSON.stringify('/repos/hero-film'), 'tw.recent': RECENT }
const LONG = `art/characters/dragon/textures/approved_for_delivery/${'dragon_body_diffuse_warm_grade_'.repeat(3)}v012.psd`
const MERGE = { branch_list: fixture('branches'), repo_merge: fixture('merge_conflict') }
const ADVANCED = { repo_log: fixture('log_graph'), branch_list: fixture('branches'), reflog_list: fixture('reflog'), rebase_start: fixture('rebase_conflict'), pick_start: fixture('pick_conflict') }

async function go(page: Page, path: string, commands: Record<string, unknown> = {}, scripts: Record<string, unknown[]> = {}) {
  await mockIpc(page, { commands: healthy(commands), scripts: scripts as never, storage: REPO })
  await page.goto(`/#/${path}`, { waitUntil: 'domcontentloaded' })
  await page.getByRole('heading', { level: 1 }).waitFor()
}
async function startMerge(page: Page) {
  await go(page, 'branches/merge', MERGE)
  await page.getByRole('button', { name: 'Start a merge' }).first().click()
  await page.getByRole('dialog', { name: 'Start a merge' }).getByRole('button', { name: 'Start merge' }).click()
  await page.getByTestId('merge-summary').waitFor()
}
async function advancedTab(page: Page, tab: string) {
  await go(page, 'settings/advanced', ADVANCED)
  await page.getByRole('tab', { name: tab }).click()
}

const F: [string, (p: Page) => Promise<void>][] = [
  // The toast and the "needs you" pill in the header are both in this one.
  ['merge-stopped-toast', startMerge],
  ['merge-stopped-activity', async (p) => { await startMerge(p); await p.locator('[data-activity-pill]').click(); await p.getByRole('dialog').waitFor() }],
  ['merge-cancel-dialog', async (p) => { await startMerge(p); await p.getByRole('button', { name: 'Cancel merge' }).click(); await p.getByRole('alertdialog').waitFor() }],
  [
    'rebase-cancel-dialog',
    async (p) => {
      await advancedTab(p, 'Rebase')
      await p.getByRole('button', { name: 'Start rebase…' }).click()
      await p.getByRole('alertdialog').getByRole('button', { name: 'Start rebase' }).click()
      await p.getByRole('button', { name: 'Cancel rebase' }).click()
      await p.getByRole('alertdialog').waitFor()
    },
  ],
  [
    'copy-cancel-dialog',
    async (p) => {
      await advancedTab(p, 'Cherry-pick')
      await p.getByLabel('Copy this version').click()
      await p.getByRole('option', { name: /Merge grade pass into main/ }).click()
      await p.getByRole('button', { name: 'Copy version' }).click()
      await p.getByRole('alertdialog').getByRole('button', { name: 'Copy version' }).click()
      await p.getByRole('button', { name: 'Cancel copy' }).click()
      await p.getByRole('alertdialog').waitFor()
    },
  ],
  [
    'changes-toast-sidebar',
    async (p) => {
      await go(p, 'files/changes')
      await p.getByRole('button', { name: 'Include all' }).click()
      await p.locator('.tw-toast').waitFor()
    },
  ],
  [
    'long-path-toast',
    async (p) => {
      const status = { ...fixture<Record<string, unknown>>('status_populated'), modified: [LONG] }
      await go(p, 'files/changes', { repo_status: status, repo_restore: { source: 'o', restored: [], deleted: [], unstaged: [], failed: [] } })
      await p.getByRole('treeitem', { name: /dragon_body/ }).click()
      await p.getByRole('button', { name: 'Discard selected (1)…' }).click()
      await p.getByRole('dialog').getByRole('button', { name: 'Discard', exact: true }).click()
      await p.locator('.tw-toast').waitFor()
    },
  ],
  [
    'stash-overwrite',
    async (p) => {
      await go(p, 'branches/stash', { stash_list: fixture('stash_list') })
      await p.getByRole('button', { name: 'Options for stash 0' }).click()
      await p.getByRole('checkbox', { name: /Overwrite my current changes/ }).click()
    },
  ],
  ['people-menu', async (p) => { await open(p, RUN, 'People'); await p.getByRole('button', { name: 'Actions for ana' }).click(); await p.getByRole('menu').waitFor() }],
  [
    'hub-tabs-pushing',
    async (p) => {
      await go(p, 'branches/sync', { remote_list: fixture('remotes') }, { repo_push: fixture('push_progress') })
      await p.getByRole('button', { name: /^Send( \d+)?$/ }).click()
      await p.locator('[data-activity-pill]').waitFor()
    },
  ],
  ['reflog', async (p) => { await advancedTab(p, 'Reflog'); await p.getByRole('list').first().waitFor() }],
  [
    'reflog-cleanup',
    async (p) => {
      await advancedTab(p, 'Reflog')
      await p.getByText('Clean up this log').click()
      await p.getByRole('button', { name: 'Remove older entries…' }).scrollIntoViewIfNeeded()
    },
  ],
  ['tree-flat', async (p) => { await go(p, 'files/changes'); await p.getByRole('button', { name: 'Flat' }).waitFor() }],
]

test.describe('batch F', () => {
  test.use({ viewport: { width: 1024, height: 700 } })
  for (const [name, arrange] of F) {
    test(name, async ({ page }, info) => {
      // Only the dark theme made the selected tab hard to see.
      test.skip(name === 'tree-flat' && info.project.name !== 'dark', 'dark only')
      await arrange(page)
      await shot(page, `f-${name}`, info.project.name, 1024)
    })
  }
})
