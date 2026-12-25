import { expect, test, type Locator, type Page } from '@playwright/test'
import { fixture, healthy, mockIpc, RECENT } from './ipc-mock'
import { openSection } from './nav'

// The smallest allowed window, and the common laptop one: what must be inside it, whole, and not
// under something else.
let W = 1024
let H = 768

const REPO = { 'tw.repo': JSON.stringify('/repos/hero-film'), 'tw.recent': RECENT }
const URL_ = 'http://127.0.0.1:4100'
const op = (extra: Record<string, unknown>) => ({ action: 'x', server: URL_, id: null, name: null, role: null, repo: null, level: null, key: null, permissions: [], keys: [], users: [], note: null, ...extra })

async function go(page: Page, path: string, commands: Record<string, unknown>) {
  await mockIpc(page, { commands: healthy(commands), storage: REPO })
  await page.goto(`/#/${path}`, { waitUntil: 'domcontentloaded' })
}
const box = async (l: Locator) => (await l.boundingBox())!
// What is drawn, not the wrappers: a squeezed chip overflows its own wrapper.
async function headerApart(page: Page) {
  const parts = page.locator('.hubhead').locator('h1, .seg, [data-activity-pill], [data-testid="server-chip"] > *, .btns').filter({ visible: true })
  const boxes = await Promise.all((await parts.all()).map(box))
  boxes.sort((a, b) => a.x - b.x)
  for (let i = 1; i < boxes.length; i++) expect(boxes[i]!.x, `header part ${i} overlaps the one before`).toBeGreaterThanOrEqual(boxes[i - 1]!.x + boxes[i - 1]!.width - 0.5)
}
// The finished pill's state word, whole: not clamped, not squeezed, not pushed out of the pill.
async function stateWord(pill: Locator, word: string) {
  const note = pill.locator('.note')
  await expect(note).toHaveText(word)
  expect(await note.evaluate((e) => e.scrollWidth <= e.clientWidth && e.scrollHeight <= e.clientHeight)).toBe(true)
  await inside(note, await box(pill))
  expect((await box(pill.locator('svg'))).width).toBeGreaterThanOrEqual(16)
}
async function inside(el: Locator, outer = { x: 0, y: 0, width: W, height: H }) {
  const b = await box(el)
  expect(b.x).toBeGreaterThanOrEqual(outer.x - 0.5)
  expect(b.y).toBeGreaterThanOrEqual(outer.y - 0.5)
  expect(b.x + b.width).toBeLessThanOrEqual(outer.x + outer.width + 0.5)
  expect(b.y + b.height).toBeLessThanOrEqual(outer.y + outer.height + 0.5)
}

for (const [w, h] of [[1024, 768], [1280, 800]] as const) {
  test.describe(`${w}x${h}`, () => {
    test.use({ viewport: { width: w, height: h } })
    test.beforeEach(() => void ([W, H] = [w, h]))

    test('a toast does not cover the merge buttons', async ({ page }) => {
      await go(page, 'branches/merge', { branch_list: fixture('branches'), repo_merge: fixture('merge_conflict') })
      await page.getByRole('button', { name: 'Start a merge' }).first().click()
      await page.getByRole('dialog', { name: 'Start a merge' }).getByRole('button', { name: 'Start merge' }).click()
      const toast = page.locator('.tw-toast').first()
      await expect(toast).toBeVisible()
      await inside(toast)
      const t = await box(toast)
      for (const name of ['Cancel merge', 'Finish merge']) {
        const b = await box(page.getByRole('button', { name }))
        expect(t.x < b.x + b.width && b.x < t.x + t.width && t.y < b.y + b.height && b.y < t.y + t.height, `toast over "${name}"`).toBe(false)
      }
    })

    test('the stash options dialog shows all of its buttons', async ({ page }) => {
      await go(page, 'branches/stash', { stash_list: fixture('stash_list') })
      await page.getByRole('button', { name: 'Options for stash 0' }).click()
      await page.getByRole('checkbox', { name: /Overwrite my current changes/ }).click()
      const dialog = page.locator('[role="dialog"], [role="alertdialog"]')
      const buttons = dialog.getByRole('button')
      expect(await buttons.count()).toBeGreaterThan(1)
      for (const b of await buttons.all()) await inside(b, await box(dialog))
    })

    test('the people table stays inside the window', async ({ page }) => {
      await mockIpc(page, {
        commands: healthy({
          server_local_list: [{ id: 'a1', name: 'Studio', state: 'running', url: URL_, port: 4100, pid: 4242, data_dir: 'server', log_path: 'server.log', lan: false }],
          auth_run: { action: 'status', server: URL_, auth_enabled: true, logged_in: true, credential_tier: 'stored login', identity: { username: 'mira', email: 'mira@studio.example', role: 'admin', grants: [] }, removed: null },
          server_users_list: op({ users: [{ id: 'u1', username: 'mira', role: 'admin' }, { id: 'u2', username: 'ana', role: 'write' }] }),
        }),
      })
      await openSection(page, 'team/server', 'Server')
      await page.getByRole('navigation', { name: 'Server pages' }).getByRole('button', { name: 'People' }).click()
      await inside(page.getByRole('button', { name: 'Actions for ana' }))
      const table = page.getByTestId('people')
      const b = await box(table)
      expect(b.x + b.width).toBeLessThanOrEqual(W)
    })

    test('the undo log keeps room for its text', async ({ page }) => {
      await go(page, 'settings/advanced', { branch_list: fixture('branches'), reflog_list: fixture('reflog') })
      await page.getByRole('tab', { name: 'Undo log (reflog)' }).click()
      const message = page.locator('[data-panel="reflog"] .row .msg').first()
      await inside(message)
      expect((await box(message)).width).toBeGreaterThan(200)
    })

    test('the header keeps its parts apart and the finished pill whole', async ({ page }) => {
      const pill = page.locator('[data-activity-pill]')

      await mockIpc(page, { commands: healthy({ remote_list: fixture('remotes') }), scripts: { repo_push: fixture('push_progress') }, storage: REPO })
      await page.goto('/#/branches/sync')
      await page.getByRole('button', { name: /^Send( \d+)?$/ }).click()
      await expect(pill).toBeVisible()
      await headerApart(page)

      const long = `art/characters/dragon/textures/approved_for_delivery/${'dragon_body_diffuse_warm_grade_'.repeat(3)}v012.psd`
      const status = { ...fixture<Record<string, unknown>>('status_populated'), modified: [long] }
      // A new page: the first one's mock cannot be replaced.
      const other = await page.context().newPage()
      await mockIpc(other, { commands: healthy({ repo_status: status, repo_restore: { source: 'o', restored: [], deleted: [], unstaged: [], failed: [] } }), storage: REPO })
      await other.goto('/#/files/changes')
      await other.getByRole('treeitem', { name: /dragon_body/ }).click()
      await other.getByRole('button', { name: 'Discard selected (1)…' }).click()
      await other.getByRole('dialog').getByRole('button', { name: 'Discard', exact: true }).click()
      const done = other.locator('[data-activity-pill]')
      await stateWord(done, 'done')
      expect((await box(done)).width).toBeLessThanOrEqual(460)
    })

    for (const [name, commands] of [
      ['a stopped server', { remote_list: { remotes: [{ name: 'origin', url: 'http://127.0.0.1:4100/team/hero' }] }, server_local_list: [{ id: 'a1', name: 'Studio', state: 'stopped', url: null, port: 4100, pid: null, data_dir: 'server', log_path: 'server.log', lan: false }] }],
      ['no remote', { remote_list: { remotes: [] } }],
    ] as const) {
      test(`the header keeps its parts apart with ${name}`, async ({ page }) => {
        // A held job puts the pill on the header: without it nothing is crowded. No reload, or the job is gone.
        await mockIpc(page, { commands: healthy(commands), scripts: { repo_add: [{ hold: true }] }, storage: REPO })
        await page.goto('/#/files/changes')
        await page.getByRole('button', { name: 'Include all', exact: true }).click()
        await page.evaluate(() => void (location.hash = '#/branches/sync'))
        await expect(page.getByTestId('server-chip')).toContainText(name === 'no remote' ? 'Publish' : /stopped/i)
        await expect(page.locator('[data-activity-pill]')).toBeVisible()
        await headerApart(page)
      })
    }

    for (const word of ['failed', 'cancelled'] as const) {
      test(`the pill says "${word}" in full after a send on Sync`, async ({ page }) => {
        const step = word === 'failed' ? { reject: { code: 'error', message: 'No.' } } : { hold: true }
        await mockIpc(page, { commands: healthy({ remote_list: fixture('remotes') }), scripts: { repo_push: [step] }, storage: REPO })
        await page.goto('/#/branches/sync')
        await page.getByRole('button', { name: /^Send( \d+)?$/ }).click()
        if (word === 'cancelled') await page.getByRole('button', { name: 'Cancel', exact: true }).click()
        await stateWord(page.locator('[data-activity-pill]'), word)
        await headerApart(page)
      })
    }

    test('the selected choice has a border of its own', async ({ page }) => {
      await go(page, 'files/changes', {})
      const on = page.locator('.seg .opt[data-state="on"]').first()
      await expect(on).toBeVisible()
      const found = await on.evaluate((el) => {
        const probe = el.appendChild(document.createElement('i'))
        probe.style.color = 'var(--border-strong)'
        const colour = getComputedStyle(probe).color
        probe.remove()
        return { colour, shadow: getComputedStyle(el).boxShadow }
      })
      expect(found.shadow).toContain('inset')
      expect(found.shadow).toContain(found.colour)
    })
  })
}
