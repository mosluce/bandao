<script setup lang="ts">
import type { FixedSchedule } from '~/types/api'
import { weekdayLabel } from '~/utils/attendance'

const props = defineProps<{
  initial?: FixedSchedule | null
  defaultDate: string
  saving: boolean
  error: string
}>()

const emit = defineEmits<{
  save: [effectiveFrom: string, schedule: FixedSchedule]
  cancel: []
}>()

// 2024-01-01 was a Monday, so day N of that month is ISO weekday N.
const WEEKDAY_OPTIONS = [1, 2, 3, 4, 5, 6, 7].map(value => ({
  value,
  label: weekdayLabel(`2024-01-0${value}`),
}))

const base = props.initial
const effectiveFrom = ref(props.defaultDate)
const weekdays = ref<number[]>(base ? [...base.weekdays] : [1, 2, 3, 4, 5])
const start = ref(base?.start ?? '09:00')
const end = ref(base?.end ?? '18:00')
const hasBreak = ref(base ? base.break_start !== null : true)
const breakStart = ref(base?.break_start ?? '12:00')
const breakEnd = ref(base?.break_end ?? '13:00')
const grace = ref(base?.late_grace_minutes ?? 0)
const countFrom = ref(base?.late_count_from ?? 'start')
const early = ref(base?.early_clock_in_minutes ?? 120)

function submit() {
  emit('save', effectiveFrom.value, {
    weekdays: [...weekdays.value].sort(),
    start: start.value,
    end: end.value,
    break_start: hasBreak.value ? breakStart.value : null,
    break_end: hasBreak.value ? breakEnd.value : null,
    late_grace_minutes: grace.value,
    late_count_from: countFrom.value,
    early_clock_in_minutes: early.value,
  })
}

const inputClass = 'mt-1 w-full rounded-md border border-slate-300 px-3 py-2 text-sm'
</script>

<template>
  <form
    class="space-y-4 rounded-lg border border-slate-200 bg-slate-50 p-4"
    @submit.prevent="submit"
  >
    <label class="block text-sm text-slate-700">
      生效日
      <input
        v-model="effectiveFrom"
        type="date"
        required
        :class="inputClass"
      >
      <span class="text-xs text-slate-500">生效日之前的出勤仍依舊設定計算。同一天再次儲存會取代原設定。</span>
    </label>

    <fieldset>
      <legend class="text-sm text-slate-700">
        工作日
      </legend>
      <div class="mt-1 flex flex-wrap gap-3">
        <label
          v-for="option in WEEKDAY_OPTIONS"
          :key="option.value"
          class="flex items-center gap-1 text-sm text-slate-700"
        >
          <input
            v-model="weekdays"
            type="checkbox"
            :value="option.value"
          >
          {{ option.label }}
        </label>
      </div>
    </fieldset>

    <div class="grid grid-cols-2 gap-3">
      <label class="text-sm text-slate-700">
        上班
        <input
          v-model="start"
          type="time"
          required
          :class="inputClass"
        >
      </label>
      <label class="text-sm text-slate-700">
        下班
        <input
          v-model="end"
          type="time"
          required
          :class="inputClass"
        >
      </label>
    </div>

    <label class="flex items-center gap-2 text-sm text-slate-700">
      <input
        v-model="hasBreak"
        type="checkbox"
      >
      有固定休息時段（不計入工時）
    </label>
    <div
      v-if="hasBreak"
      class="grid grid-cols-2 gap-3"
    >
      <label class="text-sm text-slate-700">
        休息開始
        <input
          v-model="breakStart"
          type="time"
          required
          :class="inputClass"
        >
      </label>
      <label class="text-sm text-slate-700">
        休息結束
        <input
          v-model="breakEnd"
          type="time"
          required
          :class="inputClass"
        >
      </label>
    </div>

    <div class="grid gap-3 sm:grid-cols-3">
      <label class="text-sm text-slate-700">
        遲到寬限（分鐘）
        <input
          v-model.number="grace"
          type="number"
          min="0"
          max="60"
          required
          :class="inputClass"
        >
      </label>
      <label class="text-sm text-slate-700">
        超過寬限後
        <select
          v-model="countFrom"
          :class="inputClass"
        >
          <option value="start">
            從上班時間起算
          </option>
          <option value="grace_end">
            從寬限結束起算
          </option>
        </select>
      </label>
      <label class="text-sm text-slate-700">
        可提早打卡（分鐘）
        <input
          v-model.number="early"
          type="number"
          min="0"
          max="240"
          required
          :class="inputClass"
        >
      </label>
    </div>
    <p class="text-xs text-slate-500">
      隔天進入可提早打卡的時間後，前一天仍未打下班卡就會視為缺下班卡。
    </p>

    <p
      v-if="error"
      role="alert"
      class="text-sm text-red-600"
    >
      {{ error }}
    </p>
    <div class="flex gap-2">
      <button
        type="submit"
        :disabled="saving || weekdays.length === 0"
        class="rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-60"
      >
        {{ saving ? '儲存中…' : '儲存工時' }}
      </button>
      <button
        type="button"
        :disabled="saving"
        class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm text-slate-700 hover:bg-slate-50"
        @click="emit('cancel')"
      >
        取消
      </button>
    </div>
  </form>
</template>
