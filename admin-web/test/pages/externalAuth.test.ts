import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mockNuxtImport, mountSuspended } from '@nuxt/test-utils/runtime'
import { flushPromises } from '@vue/test-utils'

import AuthSettingsPage from '~/pages/settings/auth.vue'
import type { ExternalAuthSummaryDto, OrgDto, QueryBuilder } from '~/types/api'

const { currentOrg, api } = vi.hoisted(() => ({
  currentOrg: { value: null as unknown },
  api: {
    configure: vi.fn(),
    testLogin: vi.fn(),
    sync: vi.fn(),
    listDatabases: vi.fn(),
    listTables: vi.fn(),
    listColumns: vi.fn(),
    previewQuery: vi.fn(),
  },
}))
mockNuxtImport('useAuth', () => () => ({
  currentOrg,
  isAdmin: { value: true },
  isAuthenticated: { value: true },
  ensureLoaded: vi.fn(async () => {}),
  refresh: vi.fn(async () => {}),
}))
mockNuxtImport('useExternalAuth', () => () => api)

const SELECTION: QueryBuilder = {
  schema: 'dbo',
  table: 'STAFF',
  account: { name: 'ACCT', data_type: 'varchar' },
  password: { name: 'PWD', data_type: 'varchar' },
  key: { name: 'EMP_NO', data_type: 'char' },
  display: { name: 'NAME', data_type: 'nvarchar' },
  password_case_sensitive: true,
  filters: [],
}
const GENERATED = { query: 'LOGIN SQL', list_query: 'SYNC SQL', key_col: 'EMP_NO', display_col: 'NAME' }

function setOrg(external?: Partial<ExternalAuthSummaryDto>) {
  const external_auth = external && {
    driver: 'mssql',
    host: 'db.example.com',
    port: 1433,
    database: 'hr',
    username: 'reader',
    password_set: true,
    encrypt: 'optional',
    trust_server_certificate: true,
    query: 'LOGIN SQL',
    list_query: 'SYNC SQL',
    key_col: 'EMP_NO',
    display_col: 'NAME',
    ...external,
  }
  currentOrg.value = { id: 'o1', auth_source: 'external_db', external_auth } as OrgDto
}

function column(name: string, data_type: string, identity = true) {
  return { name, data_type, nullable: true, identity, filterable: true }
}

async function mountPage() {
  const page = await mountSuspended(AuthSettingsPage)
  const button = (label: string) => {
    const found = page.findAll('button').find(b => b.text() === label)
    if (!found) throw new Error(`no button ${label}`)
    return found
  }
  const role = async (col: string, label: string) => {
    const row = page.findAll('[data-test=column]').find(r => r.text().startsWith(col))
    await row!.findAll('button').find(b => b.text() === label)!.trigger('click')
  }
  /** Lets the preview debounce elapse. */
  const settle = async () => {
    await new Promise(resolve => setTimeout(resolve, 300))
    await flushPromises()
  }
  return { page, button, role, settle }
}

beforeEach(() => {
  vi.clearAllMocks()
  const ok = { connected: true, truncated: false }
  api.listDatabases.mockResolvedValue({ ...ok, items: ['hr', 'erp'] })
  api.listTables.mockResolvedValue({
    ...ok,
    items: [
      { schema: 'dbo', name: 'DEPT', kind: 'table' },
      { schema: 'dbo', name: 'STAFF', kind: 'table' },
    ],
  })
  api.listColumns.mockResolvedValue({
    ...ok,
    items: [
      column('ACCT', 'varchar'),
      column('PWD', 'varchar'),
      column('EMP_NO', 'char'),
      column('NAME', 'nvarchar'),
      column('HIRED', 'datetime', false),
    ],
  })
  api.previewQuery.mockResolvedValue(GENERATED)
  api.configure.mockResolvedValue({})
})

describe('query builder', () => {
  it('goes from connecting to saving a selection without writing SQL', async () => {
    setOrg()
    const { page, button, role, settle } = await mountPage()
    await page.find('input[placeholder="10.0.1.20"]').setValue('db.example.com')
    await page.findAll('label').find(l => l.text().includes('連線帳號'))!.find('input').setValue('reader')
    await page.find('input[type=password]').setValue('pw')
    await page.find('[data-test=connect]').trigger('click')
    await flushPromises()
    expect(api.listDatabases.mock.calls[0]![0]).toMatchObject({ host: 'db.example.com', database: '', password: 'pw' })

    await page.find('[data-test=database]').setValue('hr')
    await flushPromises()
    await page.findAll('[data-test=table]')[1]!.trigger('click')
    await flushPromises()
    await role('ACCT', '帳號')
    await role('PWD', '密碼')
    await role('EMP_NO', '唯一識別')

    // Incomplete selections are stopped before any request.
    await button('儲存驗證設定').trigger('click')
    expect(page.text()).toContain('還沒選擇欄位：顯示名稱')
    expect(api.configure).not.toHaveBeenCalled()

    await role('NAME', '顯示名稱')
    await page.find('[data-test=add-filter]').trigger('click')
    await page.find('[aria-label=篩選值]').setValue('A')
    await settle()
    expect(page.find('[data-test=preview-login]').text()).toBe('LOGIN SQL')
    expect(api.listColumns).toHaveBeenCalledTimes(1)

    await button('儲存驗證設定').trigger('click')
    await flushPromises()
    const body = api.configure.mock.calls[0]![0]
    expect(body.external_auth.query_builder).toEqual({
      ...SELECTION,
      filters: [{ column: SELECTION.account, op: 'eq', values: ['A'] }],
    })
    expect(body.external_auth).not.toHaveProperty('query')
  })

  it('reopens a saved selection without connecting', async () => {
    setOrg({ query_builder: SELECTION })
    const { page, settle } = await mountPage()
    await settle()
    expect(api.listDatabases).not.toHaveBeenCalled()
    expect(page.findAll('[data-test=column]')).toHaveLength(4)
    expect(page.find('[data-test=preview-sync]').text()).toBe('SYNC SQL')
  })

  it('seeds manual SQL from the selection and saves without it', async () => {
    setOrg({ query_builder: SELECTION })
    const { page, button } = await mountPage()
    // Clicked before the preview debounce has elapsed.
    await page.find('[data-test=mode-manual]').trigger('click')
    await flushPromises()
    const editor = page.find<HTMLTextAreaElement>('[data-test=manual-query]')
    expect(editor.element.value).toBe('LOGIN SQL')
    await button('儲存驗證設定').trigger('click')
    await flushPromises()
    const input = api.configure.mock.calls[0]![0].external_auth
    expect(input).toMatchObject({ query: 'LOGIN SQL', list_query: 'SYNC SQL' })
    expect(input).not.toHaveProperty('query_builder')
  })

  it('opens hand-written settings in manual mode and warns before replacing them', async () => {
    setOrg({ query: 'MY SQL' })
    const { page } = await mountPage()
    expect(page.find<HTMLTextAreaElement>('[data-test=manual-query]').element.value).toBe('MY SQL')
    await page.find('[data-test=mode-builder]').trigger('click')
    await flushPromises()
    expect(page.text()).toContain('儲存後會取代手寫的內容')
    await page.find('[data-test=mode-manual]').trigger('click')
    await flushPromises()
    expect(page.find<HTMLTextAreaElement>('[data-test=manual-query]').element.value).toBe('MY SQL')
  })
})

describe('connection', () => {
  it('asks for the password again when the target changes', async () => {
    setOrg({ query_builder: SELECTION })
    const { page } = await mountPage()
    await page.find('input[placeholder="10.0.1.20"]').setValue('other.example.com')
    expect(page.text()).toContain('請重新輸入')
    await page.find('[data-test=connect]').trigger('click')
    expect(page.text()).toContain('請輸入連線密碼')
    expect(api.listDatabases).not.toHaveBeenCalled()
  })

  it('drops loaded tables when the target changes', async () => {
    setOrg({ query_builder: SELECTION })
    const { page } = await mountPage()
    await page.find('[data-test=connect]').trigger('click')
    await flushPromises()
    expect(page.findAll('[data-test=table]')).toHaveLength(2)
    await page.find('input[type=number]').setValue('1434')
    expect(page.findAll('[data-test=table]')).toHaveLength(0)
  })

  it('shows the diagnostic when the server cannot be reached', async () => {
    setOrg({ query_builder: SELECTION })
    api.listDatabases.mockResolvedValue({ connected: false, items: [], truncated: false, error: 'timed out' })
    const { page } = await mountPage()
    await page.find('[data-test=connect]').trigger('click')
    await flushPromises()
    expect(page.find('[role=alert]').text()).toBe('timed out')
  })

  it('flags saved columns that no longer exist', async () => {
    setOrg({ query_builder: { ...SELECTION, key: { name: 'OLD_ID', data_type: 'int' } } })
    const { page } = await mountPage()
    await page.find('[data-test=connect]').trigger('click')
    await flushPromises()
    expect(page.text()).toContain('請重新選擇：OLD_ID')
  })
})
