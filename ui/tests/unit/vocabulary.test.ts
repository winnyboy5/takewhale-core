// #227: one word for where versions are shared ("remote"), no CLI command
// names in labels, and raw config keys only when asked for.
import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { mount } from '@vue/test-utils'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import SettingRow from '@/views/settings/SettingRow.vue'
import { useServerStore } from '@/stores/server'

const src = (p: string) => readFileSync(join(__dirname, '../../src', p), 'utf8')
beforeEach(() => setActivePinia(createPinia()))

describe('#227 plain, consistent words', () => {
  it('no "(init)" on the start screen and no "No server" for a missing remote', () => {
    expect(src('views/WelcomeView.vue')).not.toContain('New repository (init)')
    expect(src('shell/ServerChip.vue')).not.toMatch(/>No server</)
    expect(src('shell/ServerChip.vue')).toMatch(/>No remote</)
    expect(useServerStore().stateOf(null).label).toBe('No remote')
    expect(src('views/SyncView.vue')).not.toContain('server or bucket')
    expect(src('shell/HubActions.vue')).toContain('Add a remote first')
  })

  const spec = { key: 'upload_concurrency', type: 'int', default: '4', secret: false } as never
  const props = { spec, fullKey: 'performance.upload_concurrency', label: 'Files sent at once', value: null, busy: false, env: 'TAKEWHALE_UPLOAD_CONCURRENCY' }

  it('a setting hides its config key and env name unless asked', () => {
    const off = mount(SettingRow, { props })
    expect(off.find('.key').exists()).toBe(false)
    expect(off.text()).not.toContain('TAKEWHALE_UPLOAD_CONCURRENCY')
    const on = mount(SettingRow, { props: { ...props, showKey: true } })
    expect(on.get('.key').text()).toContain('performance.upload_concurrency')
    expect(on.get('.key').text()).toContain('TAKEWHALE_UPLOAD_CONCURRENCY')
  })

  it('Settings has one "Show config keys" switch for the list', () => {
    const view = src('views/SettingsView.vue')
    expect(view).toMatch(/label="Show config keys"/)
    expect(view).toMatch(/:show-key="showKeys"/)
  })
})
