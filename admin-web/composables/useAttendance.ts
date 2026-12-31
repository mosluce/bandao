import type {
  AttendancePeriod,
  AttendanceSheetDto,
  AttendanceUserDto,
  CalendarDayDto,
  CalendarDayKind,
  ScheduleVersionDto,
  UpsertScheduleRequest,
} from '~/types/api'

/**
 * Wraps the admin-only `/attendance/*` endpoints. Every call fails with
 * `ATTENDANCE_DISABLED` while the Org's attendance toggle is off.
 */
export function useAttendance() {
  const api = useApi()

  async function sheet(month: string): Promise<AttendanceSheetDto> {
    return api<AttendanceSheetDto>('/attendance/sheet', { method: 'GET', query: { month } })
  }

  async function exportSheet(month: string): Promise<Blob> {
    return api<Blob>('/attendance/sheet/export', {
      method: 'GET',
      query: { month },
      responseType: 'blob' as 'json',
    })
  }

  async function listSchedules(): Promise<ScheduleVersionDto[]> {
    return api<ScheduleVersionDto[]>('/attendance/schedules', { method: 'GET' })
  }

  /** Replaces the version with the same target and effective date, if any. */
  async function saveSchedule(req: UpsertScheduleRequest): Promise<ScheduleVersionDto> {
    return api<ScheduleVersionDto>('/attendance/schedules', { method: 'PUT', body: req })
  }

  async function removeSchedule(id: string): Promise<void> {
    await api(`/attendance/schedules/${id}`, { method: 'DELETE' })
  }

  async function listCalendar(year: string): Promise<CalendarDayDto[]> {
    return api<CalendarDayDto[]>('/attendance/calendar', { method: 'GET', query: { year } })
  }

  async function saveCalendarDay(
    date: string,
    kind: CalendarDayKind,
    name: string | null,
  ): Promise<CalendarDayDto> {
    return api<CalendarDayDto>(`/attendance/calendar/${date}`, {
      method: 'PUT',
      body: { kind, name },
    })
  }

  async function removeCalendarDay(date: string): Promise<void> {
    await api(`/attendance/calendar/${date}`, { method: 'DELETE' })
  }

  async function listUsers(): Promise<AttendanceUserDto[]> {
    return api<AttendanceUserDto[]>('/attendance/users', { method: 'GET' })
  }

  async function updatePeriod(id: string, period: AttendancePeriod): Promise<AttendanceUserDto> {
    return api<AttendanceUserDto>(`/attendance/users/${id}`, { method: 'PATCH', body: period })
  }

  return {
    sheet,
    exportSheet,
    listSchedules,
    saveSchedule,
    removeSchedule,
    listCalendar,
    saveCalendarDay,
    removeCalendarDay,
    listUsers,
    updatePeriod,
  }
}
