import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mockNuxtImport, mountSuspended } from '@nuxt/test-utils/runtime'
import { flushPromises } from '@vue/test-utils'
import { computed, ref } from 'vue'

import DefaultLayout from '~/layouts/default.vue'
import AttendancePage from '~/pages/attendance/index.vue'
import SettingsPage from '~/pages/settings/attendance.vue'
import type { AttendanceSheetDto, FixedSchedule } from '~/types/api'

const { navigateToMock, api, updateSettings } = vi.hoisted(() => ({
  navigateToMock: vi.fn(),
  updateSettings: vi.fn(),
  api: {
    sheet: vi.fn(),
    exportSheet: vi.fn(),
    listSchedules: vi.fn(),
    saveSchedule: vi.fn(),
    removeSchedule: vi.fn(),
    listCalendar: vi.fn(),
    saveCalendarDay: vi.fn(),
    removeCalendarDay: vi.fn(),
    listUsers: vi.fn(),
    updatePeriod: vi.fn(),
  },
}))

const isAdmin = ref(true)
const enabled = ref(true)
const pendingCount = ref(0)
const refreshPendingCount = vi.fn(async () => {})
const fakeAuth = {
  currentOrg: computed(() => ({
    id: 'o1',
    name: 'Acme',
    timezone: 'Asia/Taipei',
    attendance: { enabled: enabled.value },
  })),
  user: ref({ id: 'd1', email: 'admin@example.com' }),
  memberships: ref([]),
  isAdmin,
  isAuthenticated: ref(true),
  ensureLoaded: vi.fn(async () => {}),
  refresh: vi.fn(async () => {}),
  logout: vi.fn(async () => {}),
}

mockNuxtImport('navigateTo', () => navigateToMock)
mockNuxtImport('useAuth', () => () => fakeAuth)
mockNuxtImport('useAttendance', () => () => api)
mockNuxtImport('useOrgSettings', () => () => ({ update: updateSettings }))
mockNuxtImport('useJoinRequests', () => () => ({ countOrgPending: async () => 0 }))
mockNuxtImport('usePunchCorrections', () => () => ({ pendingCount, refreshPendingCount }))

const schedule: FixedSchedule = {
  weekdays: [1, 2, 3, 4, 5],
  start: '09:00',
  end: '18:00',
  break_start: '12:00',
  break_end: '13:00',
  late_grace_minutes: 5,
  late_count_from: 'grace_end',
  early_clock_in_minutes: 120,
}

function sheet(overrides: Partial<AttendanceSheetDto> = {}): AttendanceSheetDto {
  return {
    month: '2026-01',
    timezone: 'Asia/Taipei',
    generated_at: '2026-02-01T09:00:00+08:00',
    has_org_schedule: true,
    rows: [{
      user: {
        id: 'u1',
        display_name: 'Alice',
        status: 'active',
        attendance_from: null,
        attendance_until: null,
      },
      totals: {
        scheduled_days: 22,
        scheduled_minutes: 10560,
        attended_days: 1,
        worked_minutes: 485,
        outside_schedule_minutes: 5,
        late_count: 1,
        late_minutes: 7,
        early_leave_count: 0,
        early_leave_minutes: 0,
        missing_clock_outs: 0,
        no_record_days: 21,
      },
      pending_corrections: 0,
      days: [{
        date: '2026-01-05',
        kind: 'workday',
        first_clock_in: '2026-01-05T09:07:00+08:00',
        last_clock_out: '2026-01-06T01:00:00+08:00',
        scheduled_minutes: 480,
        worked_minutes: 485,
        outside_schedule_minutes: 5,
        late_minutes: 7,
        early_leave_minutes: 0,
        missing_clock_outs: 0,
        no_record: false,
        forced_clock_out: false,
        in_progress: false,
        pending: false,
        corrected: false,
        correction_conflict: false,
      }],
    }],
    ...overrides,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  isAdmin.value = true
  enabled.value = true
  pendingCount.value = 0
  api.sheet.mockResolvedValue(sheet())
  api.listSchedules.mockResolvedValue([])
  api.listCalendar.mockResolvedValue([])
  api.listUsers.mockResolvedValue([])
  api.saveSchedule.mockResolvedValue({})
})

describe('/attendance', () => {
  it('shows totals and expands daily details', async () => {
    const page = await mountSuspended(AttendancePage)
    expect(page.text()).toContain('1／22 天')
    expect(page.text()).toContain('8:05')
    expect(page.text()).toContain('尚未納入請假')
    expect(page.text()).toContain('分享前請先確認對象')
    expect(page.text()).not.toContain('01:00（隔日）')

    await page.find('button[aria-expanded]').trigger('click')
    expect(page.text()).toContain('01:00（隔日）')
    expect(page.text()).toContain('遲到 7 分')
  })

  it('marks corrected days and links to pending requests', async () => {
    const data = sheet()
    data.rows[0]!.pending_corrections = 2
    data.rows[0]!.days[0]!.corrected = true
    data.rows[0]!.days[0]!.correction_conflict = true
    api.sheet.mockResolvedValue(data)
    const page = await mountSuspended(AttendancePage)
    expect(page.text()).toContain('2 筆補打卡申請待簽核')
    expect(page.find('a[href="/attendance/corrections"]').exists()).toBe(true)
    await page.find('button[aria-expanded]').trigger('click')
    expect(page.text()).toContain('已更正')
    expect(page.text()).toContain('更正與打卡紀錄重疊，未套用')
  })

  it('prompts for a schedule on first use', async () => {
    api.sheet.mockResolvedValue(sheet({ has_org_schedule: false }))
    const page = await mountSuspended(AttendancePage)
    expect(page.text()).toContain('尚未設定組織工時')
    expect(page.find('a[href="/settings/attendance"]').exists()).toBe(true)
  })

  it('explains the disabled state without calling the API', async () => {
    enabled.value = false
    const page = await mountSuspended(AttendancePage)
    expect(page.text()).toContain('尚未啟用出勤功能')
    expect(page.find('a[href="/settings/attendance"]').exists()).toBe(true)
    expect(api.sheet).not.toHaveBeenCalled()
  })

  it('reloads for the selected month and ignores a stale response', async () => {
    const page = await mountSuspended(AttendancePage)
    let resolveSlow!: (value: AttendanceSheetDto) => void
    api.sheet.mockReturnValueOnce(new Promise(resolve => resolveSlow = resolve))
    await page.find('input[type="month"]').setValue('2025-11')
    api.sheet.mockResolvedValueOnce(sheet({ rows: [] }))
    await page.find('input[type="month"]').setValue('2025-12')
    await flushPromises()
    resolveSlow(sheet())
    await flushPromises()
    expect(api.sheet).toHaveBeenLastCalledWith('2025-12')
    expect(page.text()).toContain('沒有可顯示的 App 使用者')
  })

  it('redirects members', async () => {
    isAdmin.value = false
    await mountSuspended(AttendancePage)
    expect(navigateToMock).toHaveBeenCalledWith('/')
    expect(api.sheet).not.toHaveBeenCalled()
  })
})

describe('/settings/attendance', () => {
  it('redirects members', async () => {
    isAdmin.value = false
    await mountSuspended(SettingsPage)
    expect(navigateToMock).toHaveBeenCalledWith('/')
    expect(api.listSchedules).not.toHaveBeenCalled()
  })

  it('only offers the toggle while disabled', async () => {
    enabled.value = false
    const page = await mountSuspended(SettingsPage)
    expect(page.text()).not.toContain('組織工時')
    await page.find('[data-testid="attendance-toggle"]').trigger('click')
    await flushPromises()
    expect(updateSettings).toHaveBeenCalledWith({ attendance_enabled: true })
    expect(fakeAuth.refresh).toHaveBeenCalled()
  })

  it('edits the Org schedule starting from the current one', async () => {
    api.listSchedules.mockResolvedValue([
      { id: 's1', app_user_id: null, effective_from: '2026-01-01', schedule },
    ])
    const page = await mountSuspended(SettingsPage)
    expect(page.text()).toContain('從寬限結束起算')
    await page.findAll('button').find(b => b.text() === '調整工時')!.trigger('click')
    await page.find('form input[type="date"]').setValue('2026-06-01')
    await page.find('form input[type="time"]').setValue('10:00')
    await page.find('form').trigger('submit')
    await flushPromises()
    expect(api.saveSchedule).toHaveBeenCalledWith({
      effective_from: '2026-06-01',
      schedule: { ...schedule, start: '10:00' },
    })
  })
})

describe('navigation', () => {
  async function links() {
    const layout = await mountSuspended(DefaultLayout, { global: { stubs: { OrgSwitcher: true } } })
    return layout.findAll('nav a').map(a => a.text())
  }

  it('shows the sheet right after the board once enabled', async () => {
    expect((await links()).slice(0, 3)).toEqual(['打卡看板', '出勤表', '補打卡簽核'])
    expect(refreshPendingCount).toHaveBeenCalledWith(true)
  })

  it('badges pending corrections', async () => {
    pendingCount.value = 3
    expect(await links()).toContain('補打卡簽核 3')
  })

  it('keeps settings reachable while disabled', async () => {
    enabled.value = false
    const labels = await links()
    expect(labels).not.toContain('出勤表')
    expect(labels).not.toContain('補打卡簽核')
    expect(refreshPendingCount).toHaveBeenCalledWith(false)
    expect(labels).toContain('出勤設定')
  })

  it('hides both from members', async () => {
    isAdmin.value = false
    const labels = await links()
    expect(labels).not.toContain('出勤表')
    expect(labels).not.toContain('補打卡簽核')
    expect(labels).not.toContain('出勤設定')
  })
})
