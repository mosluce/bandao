import type { PunchCorrectionDto, PunchCorrectionStatus } from '~/types/api'

export const CORRECTION_PAGE_SIZE = 50

/** Wraps the admin-only `/attendance/corrections/*` endpoints. */
export function usePunchCorrections() {
  const api = useApi()
  // Shared so a decision on the page updates the navigation badge at once.
  const pendingCount = useState('pending-corrections', () => 0)

  async function list(status: PunchCorrectionStatus, before?: string): Promise<PunchCorrectionDto[]> {
    return api<PunchCorrectionDto[]>('/attendance/corrections', {
      method: 'GET',
      query: { status, before, limit: CORRECTION_PAGE_SIZE },
    })
  }

  /** Best effort: the badge disappears rather than showing a stale number. */
  async function refreshPendingCount(allowed: boolean): Promise<void> {
    if (!allowed) {
      pendingCount.value = 0
      return
    }
    try {
      const result = await api<{ count: number }>('/attendance/corrections/pending-count', { method: 'GET' })
      pendingCount.value = result.count
    }
    catch {
      pendingCount.value = 0
    }
  }

  async function approve(id: string): Promise<void> {
    await api(`/attendance/corrections/${id}/approve`, { method: 'POST' })
  }

  async function reject(id: string, note?: string): Promise<void> {
    await api(`/attendance/corrections/${id}/reject`, { method: 'POST', body: { note } })
  }

  async function revoke(id: string): Promise<void> {
    await api(`/attendance/corrections/${id}/revoke`, { method: 'POST' })
  }

  return { pendingCount, list, refreshPendingCount, approve, reject, revoke }
}
