import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mockNuxtImport, mountSuspended } from '@nuxt/test-utils/runtime'
import type { DOMWrapper } from '@vue/test-utils'
import { flushPromises } from '@vue/test-utils'
import { computed, ref } from 'vue'

import CorrectionsPage from '~/pages/attendance/corrections.vue'
import type { PunchCorrectionDto } from '~/types/api'
import { ApiError } from '~/types/api'

const { navigateToMock, api } = vi.hoisted(() => ({
  navigateToMock: vi.fn(),
  api: {
    list: vi.fn(),
    refreshPendingCount: vi.fn(),
    approve: vi.fn(),
    reject: vi.fn(),
    revoke: vi.fn(),
  },
}))

const isAdmin = ref(true)
const enabled = ref(true)
const fakeAuth = {
  currentOrg: computed(() => ({ id: 'o1', name: 'Acme', attendance: { enabled: enabled.value } })),
  isAdmin,
  isAuthenticated: ref(true),
  ensureLoaded: vi.fn(async () => {}),
}

mockNuxtImport('navigateTo', () => navigateToMock)
mockNuxtImport('useAuth', () => () => fakeAuth)
mockNuxtImport('usePunchCorrections', () => () => api)

function correction(overrides: Partial<PunchCorrectionDto> = {}): PunchCorrectionDto {
  return {
    id: 'c1',
    date: '2026-01-05',
    target_event_id: 'e1',
    recorded_clock_in: '2026-01-05T09:00:00+08:00',
    recorded_clock_out: null,
    clock_in: '2026-01-05T09:00:00+08:00',
    clock_out: '2026-01-06T01:30:00+08:00',
    reason: '忘記打卡',
    status: 'pending',
    created_at: '2026-01-06T09:00:00+08:00',
    decided_at: null,
    decision_note: null,
    revoked_at: null,
    user: { id: 'u1', display_name: 'Alice', account: 'alice' },
    decided_by: null,
    revoked_by: null,
    ...overrides,
  }
}

type Page = Awaited<ReturnType<typeof mountSuspended>>

function button(page: Page, label: string): DOMWrapper<Element> {
  return page.findAll('button').find((b: DOMWrapper<Element>) => b.text() === label)!
}

/** The dialog is teleported out of the mounted tree. */
function dialogButton(label: string): HTMLButtonElement {
  return [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')]
    .find(b => b.textContent?.trim() === label)!
}

beforeEach(() => {
  vi.clearAllMocks()
  document.querySelectorAll('[role="dialog"]').forEach(el => el.parentElement?.remove())
  isAdmin.value = true
  enabled.value = true
  api.list.mockResolvedValue([correction()])
  for (const fn of [api.approve, api.reject, api.revoke, api.refreshPendingCount]) {
    fn.mockResolvedValue(undefined)
  }
})

describe('/attendance/corrections', () => {
  it('compares recorded and requested times', async () => {
    const page = await mountSuspended(CorrectionsPage)
    expect(api.list).toHaveBeenCalledWith('pending', undefined)
    expect(page.text()).toContain('09:00 – 缺下班卡')
    expect(page.text()).toContain('09:00 – 01:30（隔日）')
    expect(page.text()).toContain('忘記打卡')
  })

  it('approves, then refreshes the list and the badge', async () => {
    const page = await mountSuspended(CorrectionsPage)
    api.list.mockResolvedValue([])
    await button(page, '核准').trigger('click')
    await flushPromises()
    expect(api.approve).toHaveBeenCalledWith('c1')
    expect(api.refreshPendingCount).toHaveBeenCalledWith(true)
    expect(page.text()).toContain('沒有待簽核的申請')
  })

  it('explains a conflict', async () => {
    api.approve.mockRejectedValue(new ApiError(409, 'CORRECTION_CONFLICT', 'conflict'))
    const page = await mountSuspended(CorrectionsPage)
    await button(page, '核准').trigger('click')
    await flushPromises()
    expect(page.find('[role="alert"]').text()).toContain('與目前的打卡紀錄重疊')
  })

  it('rejects with a note', async () => {
    const page = await mountSuspended(CorrectionsPage)
    await button(page, '駁回').trigger('click')
    const note = document.querySelector<HTMLTextAreaElement>('[role="dialog"] textarea')!
    note.value = ' 當天請假 '
    note.dispatchEvent(new Event('input'))
    await flushPromises()
    dialogButton('確認駁回').click()
    await flushPromises()
    expect(api.reject).toHaveBeenCalledWith('c1', '當天請假')
    page.unmount()
  })

  it('revokes only after confirmation', async () => {
    const page = await mountSuspended(CorrectionsPage)
    api.list.mockResolvedValue([correction({
      status: 'approved',
      decided_at: '2026-01-07T10:00:00+08:00',
      decided_by: 'boss@example.com',
    })])
    await button(page, '已核准').trigger('click')
    await flushPromises()
    expect(api.list).toHaveBeenLastCalledWith('approved', undefined)
    expect(page.text()).toContain('boss@example.com')
    await button(page, '撤銷核准').trigger('click')
    expect(api.revoke).not.toHaveBeenCalled()
    dialogButton('確認撤銷').click()
    await flushPromises()
    expect(api.revoke).toHaveBeenCalledWith('c1')
    page.unmount()
  })

  it('pages through long lists', async () => {
    api.list.mockResolvedValueOnce(
      Array.from({ length: 50 }, (_, i) => correction({ id: `c${i}` })),
    )
    const page = await mountSuspended(CorrectionsPage)
    await button(page, '載入更多').trigger('click')
    await flushPromises()
    expect(api.list).toHaveBeenLastCalledWith('pending', 'c49')
    expect(button(page, '載入更多')).toBeUndefined()
  })

  it('explains the disabled state and redirects members', async () => {
    enabled.value = false
    const page = await mountSuspended(CorrectionsPage)
    expect(page.text()).toContain('尚未啟用出勤功能')
    isAdmin.value = false
    await mountSuspended(CorrectionsPage)
    expect(navigateToMock).toHaveBeenCalledWith('/')
    expect(api.list).not.toHaveBeenCalled()
  })
})
