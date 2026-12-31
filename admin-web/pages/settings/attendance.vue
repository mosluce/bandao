<script setup lang="ts">
import type {
  AttendanceUserDto,
  CalendarDayDto,
  CalendarDayKind,
  FixedSchedule,
  ScheduleVersionDto,
} from '~/types/api'
import { describeSchedule, todayInTimezone, weekdayLabel } from '~/utils/attendance'

definePageMeta({ middleware: 'auth' })

const auth = useAuth()
const orgSettings = useOrgSettings()
const attendance = useAttendance()

const enabled = computed(() => auth.currentOrg.value?.attendance.enabled ?? false)
const today = computed(() => todayInTimezone(auth.currentOrg.value?.timezone ?? 'Asia/Taipei'))

const schedules = ref<ScheduleVersionDto[]>([])
const users = ref<AttendanceUserDto[]>([])
const calendar = ref<CalendarDayDto[]>([])
const year = ref(today.value.slice(0, 4))
const loading = ref(false)
const error = ref('')
const busy = ref(false)

/** Runs one mutation at a time and reports its failure. */
async function run(action: () => Promise<void>): Promise<boolean> {
  error.value = ''
  busy.value = true
  try {
    await action()
    return true
  }
  catch (err) {
    error.value = err instanceof Error ? err.message : '操作失敗'
    return false
  }
  finally {
    busy.value = false
  }
}

let requestId = 0

async function load() {
  const current = ++requestId
  schedules.value = []
  users.value = []
  calendar.value = []
  closeEditors()
  error.value = ''
  if (!enabled.value) return
  loading.value = true
  try {
    const [s, u, c] = await Promise.all([
      attendance.listSchedules(),
      attendance.listUsers(),
      attendance.listCalendar(year.value),
    ])
    if (current !== requestId) return
    schedules.value = s
    users.value = u
    calendar.value = c
    for (const user of u) resetPeriod(user)
  }
  catch (err) {
    if (current === requestId) error.value = err instanceof Error ? err.message : '載入失敗'
  }
  finally {
    if (current === requestId) loading.value = false
  }
}

async function toggleEnabled() {
  await run(async () => {
    await orgSettings.update({ attendance_enabled: !enabled.value })
    await auth.refresh()
  })
}

// --- Schedules ---

/** `'org'`, an AppUser id, or null when no form is open. */
const editing = ref<string | null>(null)
const selectedUserId = ref('')
const revertDate = ref(today.value)

function newestFirst(target: string | null): ScheduleVersionDto[] {
  return schedules.value.filter(v => v.app_user_id === target).reverse()
}

const orgVersions = computed(() => newestFirst(null))
const userVersions = computed(() => selectedUserId.value ? newestFirst(selectedUserId.value) : [])
const overriddenIds = computed(() => new Set(schedules.value.map(v => v.app_user_id)))
const orgLatest = computed(() => orgVersions.value[0]?.schedule ?? null)
const userLatest = computed(() => userVersions.value.find(v => v.schedule)?.schedule ?? orgLatest.value)

function closeEditors() {
  editing.value = null
}

watch(selectedUserId, closeEditors)

async function saveSchedule(target: string | null, effectiveFrom: string, schedule: FixedSchedule | null) {
  const ok = await run(async () => {
    await attendance.saveSchedule({
      ...(target ? { app_user_id: target } : {}),
      effective_from: effectiveFrom,
      schedule,
    })
    schedules.value = await attendance.listSchedules()
  })
  if (ok) closeEditors()
}

async function removeSchedule(version: ScheduleVersionDto) {
  if (!window.confirm(`刪除 ${version.effective_from} 起的工時設定？該日之後的出勤會改用前一筆設定重新計算。`)) return
  await run(async () => {
    await attendance.removeSchedule(version.id)
    schedules.value = await attendance.listSchedules()
  })
}

// --- Calendar ---

const newDate = ref('')
const newKind = ref<CalendarDayKind>('day_off')
const newName = ref('')

async function loadCalendar() {
  if (!enabled.value || !/^\d{4}$/.test(year.value)) return
  await run(async () => {
    calendar.value = await attendance.listCalendar(year.value)
  })
}

async function addCalendarDay() {
  const date = newDate.value
  const ok = await run(async () => {
    await attendance.saveCalendarDay(date, newKind.value, newName.value.trim() || null)
    year.value = date.slice(0, 4)
    calendar.value = await attendance.listCalendar(year.value)
  })
  if (ok) {
    newDate.value = ''
    newName.value = ''
  }
}

async function removeCalendarDay(date: string) {
  await run(async () => {
    await attendance.removeCalendarDay(date)
    calendar.value = calendar.value.filter(d => d.date !== date)
  })
}

// --- Attendance periods ---

const periods = ref<Record<string, { from: string, until: string }>>({})

function resetPeriod(user: AttendanceUserDto) {
  periods.value[user.id] = {
    from: user.attendance_from ?? '',
    until: user.attendance_until ?? '',
  }
}

function periodChanged(user: AttendanceUserDto): boolean {
  const draft = periods.value[user.id]
  return !!draft
    && (draft.from !== (user.attendance_from ?? '') || draft.until !== (user.attendance_until ?? ''))
}

async function savePeriod(user: AttendanceUserDto) {
  const draft = periods.value[user.id]
  if (!draft) return
  await run(async () => {
    const updated = await attendance.updatePeriod(user.id, {
      attendance_from: draft.from || null,
      attendance_until: draft.until || null,
    })
    users.value = users.value.map(u => u.id === updated.id ? updated : u)
    resetPeriod(updated)
  })
}

watch([() => auth.currentOrg.value?.id, enabled], ([orgId], [previousOrgId]) => {
  if (orgId !== previousOrgId) selectedUserId.value = ''
  load()
})

if (auth.isAdmin.value) await load()
else await navigateTo('/')

const cardClass = 'space-y-4 rounded-xl border border-slate-200 bg-white p-6 shadow-sm'
const secondaryButton = 'rounded-md border border-slate-300 bg-white px-3 py-2 text-sm text-slate-700 hover:bg-slate-50 disabled:opacity-60'
const inputClass = 'rounded-md border border-slate-300 bg-white px-3 py-2 text-sm'
</script>

<template>
  <main class="min-h-screen px-4 py-10">
    <div class="mx-auto max-w-4xl space-y-6">
      <header>
        <h1 class="text-2xl font-semibold text-slate-900">
          出勤設定
        </h1>
        <p class="text-sm text-slate-500">
          {{ auth.currentOrg.value?.name }}
        </p>
      </header>

      <p
        v-if="error"
        role="alert"
        class="rounded-md border border-red-200 bg-red-50 px-4 py-3 text-sm text-red-700"
      >
        {{ error }}
      </p>

      <section :class="cardClass">
        <label class="flex items-start gap-3 text-sm text-slate-700">
          <input
            type="checkbox"
            :checked="enabled"
            :disabled="busy"
            class="mt-0.5"
            data-testid="attendance-toggle"
            @click.prevent="toggleEnabled"
          >
          <span>
            <span class="font-medium text-slate-900">啟用出勤功能</span><br>
            依固定工時產生月出勤表。已有其他 HR 系統的組織可以不啟用；停用不會刪除設定。
          </span>
        </label>
        <p
          v-if="enabled"
          class="text-xs text-slate-500"
        >
          出勤日期以組織時區（{{ auth.currentOrg.value?.timezone }}）計算；修改組織時區會連同過去月份一起重新計算。
        </p>
      </section>

      <p
        v-if="loading"
        class="text-sm text-slate-500"
      >
        載入中…
      </p>

      <template v-if="enabled && !loading">
        <section :class="cardClass">
          <div class="flex items-center justify-between gap-4">
            <h2 class="font-semibold text-slate-900">
              組織工時
            </h2>
            <button
              v-if="editing !== 'org'"
              type="button"
              :class="secondaryButton"
              @click="editing = 'org'"
            >
              {{ orgVersions.length ? '調整工時' : '設定工時' }}
            </button>
          </div>
          <ScheduleForm
            v-if="editing === 'org'"
            :initial="orgLatest"
            :default-date="orgVersions.length ? today : `${today.slice(0, 7)}-01`"
            :saving="busy"
            :error="error"
            @save="(date: string, schedule: FixedSchedule) => saveSchedule(null, date, schedule)"
            @cancel="closeEditors"
          />
          <p
            v-if="orgVersions.length === 0"
            class="text-sm text-slate-500"
          >
            尚未設定。設定後才能判定遲到、早退與無打卡紀錄。
          </p>
          <ul class="divide-y divide-slate-200">
            <li
              v-for="version in orgVersions"
              :key="version.id"
              class="flex items-start justify-between gap-4 py-2 text-sm text-slate-700"
            >
              <span>
                <span class="font-medium">{{ version.effective_from }} 起</span><br>
                {{ version.schedule ? describeSchedule(version.schedule) : '' }}
              </span>
              <button
                type="button"
                :disabled="busy"
                class="shrink-0 text-red-600 hover:underline"
                @click="removeSchedule(version)"
              >
                刪除
              </button>
            </li>
          </ul>
        </section>

        <section :class="cardClass">
          <h2 class="font-semibold text-slate-900">
            個別員工工時
          </h2>
          <label class="block text-sm text-slate-700">
            員工
            <select
              v-model="selectedUserId"
              class="mt-1 block w-full"
              :class="inputClass"
            >
              <option value="">
                請選擇
              </option>
              <option
                v-for="user in users"
                :key="user.id"
                :value="user.id"
              >
                {{ user.display_name }}{{ overriddenIds.has(user.id) ? '（有個別設定）' : '' }}
              </option>
            </select>
          </label>
          <template v-if="selectedUserId">
            <ScheduleForm
              v-if="editing === selectedUserId"
              :key="selectedUserId"
              :initial="userLatest"
              :default-date="today"
              :saving="busy"
              :error="error"
              @save="(date: string, schedule: FixedSchedule) => saveSchedule(selectedUserId, date, schedule)"
              @cancel="closeEditors"
            />
            <div
              v-else
              class="flex flex-wrap items-end gap-2"
            >
              <button
                type="button"
                :class="secondaryButton"
                @click="editing = selectedUserId"
              >
                新增個別工時
              </button>
              <template v-if="userVersions.length">
                <label class="text-sm text-slate-700">
                  恢復日期
                  <input
                    v-model="revertDate"
                    type="date"
                    class="mt-1 block"
                    :class="inputClass"
                  >
                </label>
                <button
                  type="button"
                  :disabled="busy || !revertDate"
                  :class="secondaryButton"
                  @click="saveSchedule(selectedUserId, revertDate, null)"
                >
                  恢復組織工時
                </button>
              </template>
            </div>
            <p
              v-if="userVersions.length === 0"
              class="text-sm text-slate-500"
            >
              目前沿用組織工時。
            </p>
            <ul class="divide-y divide-slate-200">
              <li
                v-for="version in userVersions"
                :key="version.id"
                class="flex items-start justify-between gap-4 py-2 text-sm text-slate-700"
              >
                <span>
                  <span class="font-medium">{{ version.effective_from }} 起</span><br>
                  {{ version.schedule ? describeSchedule(version.schedule) : '恢復組織工時' }}
                </span>
                <button
                  type="button"
                  :disabled="busy"
                  class="shrink-0 text-red-600 hover:underline"
                  @click="removeSchedule(version)"
                >
                  刪除
                </button>
              </li>
            </ul>
          </template>
        </section>

        <section :class="cardClass">
          <div class="flex items-center justify-between gap-4">
            <h2 class="font-semibold text-slate-900">
              休假日曆
            </h2>
            <label class="text-sm text-slate-700">
              年份
              <input
                v-model="year"
                type="text"
                inputmode="numeric"
                maxlength="4"
                class="ml-2 w-20"
                :class="inputClass"
                @change="loadCalendar"
              >
            </label>
          </div>
          <p class="text-sm text-slate-500">
            系統不會自動帶入國定假日，請依公司實際放假日標記。
          </p>
          <form
            class="flex flex-wrap items-end gap-2"
            @submit.prevent="addCalendarDay"
          >
            <label class="text-sm text-slate-700">
              日期
              <input
                v-model="newDate"
                type="date"
                required
                class="mt-1 block"
                :class="inputClass"
              >
            </label>
            <label class="text-sm text-slate-700">
              類型
              <select
                v-model="newKind"
                class="mt-1 block"
                :class="inputClass"
              >
                <option value="day_off">
                  放假
                </option>
                <option value="workday">
                  補班
                </option>
              </select>
            </label>
            <label class="text-sm text-slate-700">
              名稱（選填）
              <input
                v-model="newName"
                type="text"
                maxlength="60"
                class="mt-1 block"
                :class="inputClass"
              >
            </label>
            <button
              type="submit"
              :disabled="busy"
              :class="secondaryButton"
            >
              加入
            </button>
          </form>
          <p
            v-if="calendar.length === 0"
            class="text-sm text-slate-500"
          >
            {{ year }} 年尚無標記。
          </p>
          <ul class="divide-y divide-slate-200">
            <li
              v-for="day in calendar"
              :key="day.date"
              class="flex items-center justify-between gap-4 py-2 text-sm text-slate-700"
            >
              <span>
                {{ day.date }}（{{ weekdayLabel(day.date) }}）
                {{ day.kind === 'day_off' ? '放假' : '補班' }}
                <span class="text-slate-500">{{ day.name }}</span>
              </span>
              <button
                type="button"
                :disabled="busy"
                class="text-red-600 hover:underline"
                @click="removeCalendarDay(day.date)"
              >
                移除
              </button>
            </li>
          </ul>
        </section>

        <section :class="cardClass">
          <h2 class="font-semibold text-slate-900">
            出勤起訖日
          </h2>
          <p class="text-sm text-slate-500">
            起日留空時，從帳號建立日起算。員工離職時請填迄日，否則停用後的日子不會列入判定。
          </p>
          <p
            v-if="users.length === 0"
            class="text-sm text-slate-500"
          >
            尚無 App 使用者。
          </p>
          <ul class="divide-y divide-slate-200">
            <li
              v-for="user in users"
              :key="user.id"
              class="flex flex-wrap items-center gap-2 py-3 text-sm text-slate-700"
            >
              <span class="w-40 truncate font-medium">
                {{ user.display_name }}
                <span
                  v-if="user.status === 'disabled'"
                  class="text-xs font-normal text-slate-400"
                >已停用</span>
              </span>
              <template v-if="periods[user.id]">
                <input
                  v-model="periods[user.id]!.from"
                  type="date"
                  :aria-label="`${user.display_name} 起日`"
                  :class="inputClass"
                >
                <span>至</span>
                <input
                  v-model="periods[user.id]!.until"
                  type="date"
                  :aria-label="`${user.display_name} 迄日`"
                  :class="inputClass"
                >
              </template>
              <button
                v-if="periodChanged(user)"
                type="button"
                :disabled="busy"
                :class="secondaryButton"
                @click="savePeriod(user)"
              >
                儲存
              </button>
            </li>
          </ul>
        </section>
      </template>
    </div>
  </main>
</template>
