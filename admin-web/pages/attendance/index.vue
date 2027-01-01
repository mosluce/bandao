<script setup lang="ts">
import type { AttendanceSheetDto, AttendanceTotalsDto } from '~/types/api'
import { clockTime, dayNotes, formatMinutes, todayInTimezone, weekdayLabel } from '~/utils/attendance'

definePageMeta({ middleware: 'auth' })

const auth = useAuth()
const attendance = useAttendance()

const enabled = computed(() => auth.currentOrg.value?.attendance.enabled ?? false)
const month = ref(todayInTimezone(auth.currentOrg.value?.timezone ?? 'Asia/Taipei').slice(0, 7))
const sheet = ref<AttendanceSheetDto | null>(null)
const loading = ref(false)
const loadError = ref('')
const exporting = ref(false)
const exportError = ref('')
const openUserId = ref<string | null>(null)

// Discards responses that arrive after a newer month or Org was requested.
let requestId = 0

async function load() {
  const current = ++requestId
  sheet.value = null
  loadError.value = ''
  exportError.value = ''
  if (!enabled.value || !month.value) {
    loading.value = false
    return
  }
  loading.value = true
  try {
    const result = await attendance.sheet(month.value)
    if (current === requestId) sheet.value = result
  }
  catch (err) {
    if (current === requestId) loadError.value = err instanceof Error ? err.message : '載入失敗'
  }
  finally {
    if (current === requestId) loading.value = false
  }
}

async function download() {
  exportError.value = ''
  exporting.value = true
  const target = month.value
  try {
    const url = URL.createObjectURL(await attendance.exportSheet(target))
    const link = document.createElement('a')
    link.href = url
    link.download = `bandao-attendance-${target}.xlsx`
    link.click()
    URL.revokeObjectURL(url)
  }
  catch (err) {
    exportError.value = err instanceof Error ? err.message : '匯出失敗'
  }
  finally {
    exporting.value = false
  }
}

function toggle(id: string) {
  openUserId.value = openUserId.value === id ? null : id
}

const pendingCorrections = computed(
  () => sheet.value?.rows.reduce((sum, row) => sum + row.pending_corrections, 0) ?? 0,
)

const COLUMNS: { label: string, value: (t: AttendanceTotalsDto) => string }[] = [
  { label: '出勤／應出勤', value: t => `${t.attended_days}／${t.scheduled_days} 天` },
  { label: '實際工時', value: t => formatMinutes(t.worked_minutes) },
  { label: '班外時間', value: t => formatMinutes(t.outside_schedule_minutes) },
  { label: '遲到', value: t => t.late_count ? `${t.late_count} 次／${t.late_minutes} 分` : '—' },
  { label: '早退', value: t => t.early_leave_count ? `${t.early_leave_count} 次／${t.early_leave_minutes} 分` : '—' },
  { label: '缺下班卡', value: t => t.missing_clock_outs ? `${t.missing_clock_outs} 次` : '—' },
  { label: '無打卡紀錄', value: t => t.no_record_days ? `${t.no_record_days} 天` : '—' },
]

const KIND_LABELS = {
  workday: '工作日',
  day_off: '休假日',
  no_schedule: '未設定工時',
  not_tracked: '不列入',
} as const

watch([month, () => auth.currentOrg.value?.id, enabled], load)

if (auth.isAdmin.value) await load()
else await navigateTo('/')
</script>

<template>
  <main class="min-h-screen px-4 py-10">
    <div class="mx-auto max-w-6xl space-y-6">
      <header class="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 class="text-2xl font-semibold text-slate-900">
            出勤表
          </h1>
          <p class="text-sm text-slate-500">
            {{ auth.currentOrg.value?.name }}
          </p>
        </div>
        <div
          v-if="enabled"
          class="flex flex-wrap items-end gap-2"
        >
          <label class="text-sm text-slate-700">
            月份
            <input
              v-model="month"
              type="month"
              required
              class="mt-1 block rounded-md border border-slate-300 bg-white px-3 py-2 text-sm"
            >
          </label>
          <button
            type="button"
            :disabled="exporting || !sheet"
            class="rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-60"
            @click="download"
          >
            {{ exporting ? '匯出中…' : '匯出 xlsx' }}
          </button>
        </div>
      </header>

      <section
        v-if="!enabled"
        class="rounded-xl border border-slate-200 bg-white p-6 text-sm text-slate-700 shadow-sm"
      >
        這個組織尚未啟用出勤功能。
        <NuxtLink
          to="/settings/attendance"
          class="font-medium text-slate-900 underline"
        >前往出勤設定</NuxtLink>
      </section>

      <template v-else>
        <p class="rounded-md border border-amber-200 bg-amber-50 px-4 py-3 text-sm text-amber-900">
          尚未納入請假，請假日會顯示為無打卡紀錄；班外時間未經加班認定。匯出檔含員工個資，分享前請先確認對象可以取得。
        </p>
        <p
          v-if="exportError || loadError"
          role="alert"
          class="text-sm text-red-600"
        >
          {{ exportError || loadError }}
        </p>
        <p
          v-if="loading"
          class="text-sm text-slate-500"
        >
          載入中…
        </p>

        <p
          v-if="pendingCorrections > 0"
          class="rounded-md border border-slate-200 bg-white px-4 py-3 text-sm text-slate-700"
        >
          這個月份有 {{ pendingCorrections }} 筆補打卡申請待簽核，核准後數字會改變。
          <NuxtLink
            to="/attendance/corrections"
            class="font-medium text-slate-900 underline"
          >前往簽核</NuxtLink>
        </p>

        <section
          v-if="sheet && !sheet.has_org_schedule"
          class="rounded-xl border border-slate-200 bg-white p-6 text-sm text-slate-700 shadow-sm"
        >
          尚未設定組織工時，因此無法判定遲到、早退與無打卡紀錄。
          <NuxtLink
            to="/settings/attendance"
            class="font-medium text-slate-900 underline"
          >設定工時</NuxtLink>
        </section>

        <p
          v-if="sheet && sheet.rows.length === 0"
          class="rounded-xl border border-slate-200 bg-white px-6 py-8 text-center text-sm text-slate-500 shadow-sm"
        >
          這個月份沒有可顯示的 App 使用者。
        </p>

        <section
          v-if="sheet && sheet.rows.length > 0"
          class="overflow-x-auto rounded-xl border border-slate-200 bg-white shadow-sm"
        >
          <table class="w-full whitespace-nowrap text-left text-sm">
            <thead class="bg-slate-50 text-xs text-slate-500">
              <tr>
                <th class="px-4 py-3 font-medium">
                  姓名
                </th>
                <th
                  v-for="column in COLUMNS"
                  :key="column.label"
                  class="px-4 py-3 font-medium"
                >
                  {{ column.label }}
                </th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-200">
              <template
                v-for="row in sheet.rows"
                :key="row.user.id"
              >
                <tr>
                  <td class="px-4 py-3">
                    <button
                      type="button"
                      :aria-expanded="openUserId === row.user.id"
                      class="font-medium text-slate-900 hover:underline"
                      @click="toggle(row.user.id)"
                    >
                      {{ openUserId === row.user.id ? '▾' : '▸' }} {{ row.user.display_name }}
                    </button>
                    <span
                      v-if="row.user.status === 'disabled'"
                      class="ml-1 text-xs text-slate-400"
                    >已停用</span>
                  </td>
                  <td
                    v-for="column in COLUMNS"
                    :key="column.label"
                    class="px-4 py-3 text-slate-700"
                  >
                    {{ column.value(row.totals) }}
                  </td>
                </tr>
                <tr v-if="openUserId === row.user.id">
                  <td
                    :colspan="COLUMNS.length + 1"
                    class="bg-slate-50 px-4 py-3"
                  >
                    <table class="w-full text-xs">
                      <thead class="text-slate-500">
                        <tr>
                          <th class="py-1 pr-4 font-medium">
                            日期
                          </th>
                          <th class="py-1 pr-4 font-medium">
                            類型
                          </th>
                          <th class="py-1 pr-4 font-medium">
                            上班
                          </th>
                          <th class="py-1 pr-4 font-medium">
                            下班
                          </th>
                          <th class="py-1 pr-4 font-medium">
                            工時
                          </th>
                          <th class="py-1 pr-4 font-medium">
                            班外
                          </th>
                          <th class="py-1 font-medium">
                            備註
                          </th>
                        </tr>
                      </thead>
                      <tbody>
                        <tr
                          v-for="day in row.days"
                          :key="day.date"
                          :class="day.kind === 'workday' ? 'text-slate-700' : 'text-slate-400'"
                        >
                          <td class="py-1 pr-4">
                            {{ day.date.slice(5) }}（{{ weekdayLabel(day.date) }}）
                          </td>
                          <td class="py-1 pr-4">
                            {{ KIND_LABELS[day.kind] }}
                          </td>
                          <td class="py-1 pr-4">
                            {{ clockTime(day.first_clock_in, day.date) }}
                          </td>
                          <td class="py-1 pr-4">
                            {{ clockTime(day.last_clock_out, day.date) }}
                          </td>
                          <td class="py-1 pr-4">
                            {{ day.worked_minutes ? formatMinutes(day.worked_minutes) : '—' }}
                          </td>
                          <td class="py-1 pr-4">
                            {{ day.outside_schedule_minutes ? formatMinutes(day.outside_schedule_minutes) : '—' }}
                          </td>
                          <td class="py-1">
                            {{ dayNotes(day).join('、') }}
                          </td>
                        </tr>
                      </tbody>
                    </table>
                  </td>
                </tr>
              </template>
            </tbody>
          </table>
        </section>
      </template>
    </div>
  </main>
</template>
