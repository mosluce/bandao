import type { AttendanceDayDto, FixedSchedule } from '~/types/api'

const WEEKDAYS = ['一', '二', '三', '四', '五', '六', '日']

/** `485` → `8:05`. */
export function formatMinutes(minutes: number): string {
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}`
}

/** `YYYY-MM-DD` for the current date in `timezone`. */
export function todayInTimezone(timezone: string, now: Date = new Date()): string {
  // en-CA formats as YYYY-MM-DD.
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: timezone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(now)
}

export function weekdayLabel(date: string): string {
  const day = new Date(`${date}T00:00:00Z`).getUTCDay()
  return WEEKDAYS[(day + 6) % 7]!
}

/**
 * Wall time from a server timestamp, which already carries the Org's offset.
 * A clock-out on a later date than `date` is marked, since shifts may cross
 * midnight.
 */
export function clockTime(iso: string | null | undefined, date: string): string {
  if (!iso) return '—'
  const time = iso.slice(11, 16)
  return iso.slice(0, 10) === date ? time : `${time}（隔日）`
}

export function describeSchedule(s: FixedSchedule): string {
  const days = s.weekdays.map(d => WEEKDAYS[d - 1]).join('、')
  const rest = s.break_start && s.break_end ? `，休息 ${s.break_start}–${s.break_end}` : ''
  const from = s.late_count_from === 'start' ? '從上班時間起算' : '從寬限結束起算'
  return `週${days}　${s.start}–${s.end}${rest}；遲到寬限 ${s.late_grace_minutes} 分鐘，${from}；可提早 ${s.early_clock_in_minutes} 分鐘打卡`
}

/** What an admin should notice about a day, most important first. */
export function dayNotes(day: AttendanceDayDto): string[] {
  const notes: string[] = []
  if (day.no_record) notes.push('無打卡紀錄')
  if (day.missing_clock_outs > 0) notes.push('缺下班卡')
  if (day.late_minutes > 0) notes.push(`遲到 ${day.late_minutes} 分`)
  if (day.early_leave_minutes > 0) notes.push(`早退 ${day.early_leave_minutes} 分`)
  if (day.correction_conflict) notes.push('更正與打卡紀錄重疊，未套用')
  if (day.corrected) notes.push('已更正')
  if (day.forced_clock_out) notes.push('管理員強制收班')
  if (day.in_progress) notes.push('上班中')
  if (day.calendar_name) notes.push(day.calendar_name)
  return notes
}
