import { describe, expect, it } from 'vitest'
import { clockTime, formatMinutes, todayInTimezone, weekdayLabel } from '~/utils/attendance'

describe('attendance utils', () => {
  it('formats minutes as hours', () => {
    expect(formatMinutes(0)).toBe('0:00')
    expect(formatMinutes(485)).toBe('8:05')
  })

  it('resolves today in the Org timezone, not the browser one', () => {
    const now = new Date('2026-01-31T17:00:00Z')
    expect(todayInTimezone('Asia/Taipei', now)).toBe('2026-02-01')
    expect(todayInTimezone('UTC', now)).toBe('2026-01-31')
  })

  it('labels weekdays independent of the browser timezone', () => {
    expect(weekdayLabel('2026-01-05')).toBe('一')
    expect(weekdayLabel('2026-01-11')).toBe('日')
  })

  it('marks a clock-out on the following day', () => {
    expect(clockTime('2026-01-05T18:00:00+08:00', '2026-01-05')).toBe('18:00')
    expect(clockTime('2026-01-06T01:00:00+08:00', '2026-01-05')).toBe('01:00（隔日）')
    expect(clockTime(undefined, '2026-01-05')).toBe('—')
  })
})
