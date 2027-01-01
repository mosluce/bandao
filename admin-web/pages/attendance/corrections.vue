<script setup lang="ts">
import type { PunchCorrectionDto, PunchCorrectionStatus } from '~/types/api'
import { ApiError } from '~/types/api'
import { CORRECTION_PAGE_SIZE } from '~/composables/usePunchCorrections'
import { clockTime, weekdayLabel } from '~/utils/attendance'

definePageMeta({ middleware: 'auth' })

const NOTE_MAX = 200

const STATUSES: { value: PunchCorrectionStatus, label: string }[] = [
  { value: 'pending', label: '待簽核' },
  { value: 'approved', label: '已核准' },
  { value: 'rejected', label: '已駁回' },
  { value: 'revoked', label: '已撤銷核准' },
  { value: 'withdrawn', label: '員工撤回' },
]

const auth = useAuth()
const corrections = usePunchCorrections()

const enabled = computed(() => auth.currentOrg.value?.attendance.enabled ?? false)
const status = ref<PunchCorrectionStatus>('pending')
const items = ref<PunchCorrectionDto[]>([])
const hasMore = ref(false)
const loading = ref(false)
const loadError = ref('')
const actionError = ref('')
const busyId = ref<string | null>(null)
const dialog = ref<{ kind: 'reject' | 'revoke', item: PunchCorrectionDto } | null>(null)
const note = ref('')

const statusLabel = computed(() => STATUSES.find(s => s.value === status.value)!.label)

// Discards responses that arrive after another filter or Org was selected.
let requestId = 0

async function load(more = false) {
  const current = ++requestId
  loadError.value = ''
  if (!more) items.value = []
  if (!enabled.value) {
    loading.value = false
    return
  }
  loading.value = true
  try {
    const page = await corrections.list(status.value, more ? items.value.at(-1)?.id : undefined)
    if (current !== requestId) return
    items.value = [...items.value, ...page]
    hasMore.value = page.length === CORRECTION_PAGE_SIZE
  }
  catch (err) {
    if (current === requestId) loadError.value = err instanceof Error ? err.message : '載入失敗'
  }
  finally {
    if (current === requestId) loading.value = false
  }
}

async function act(item: PunchCorrectionDto, action: () => Promise<void>) {
  actionError.value = ''
  busyId.value = item.id
  try {
    await action()
    dialog.value = null
  }
  catch (err) {
    actionError.value = err instanceof ApiError && err.code === 'CORRECTION_CONFLICT'
      ? '無法完成：這筆申請已被處理，或與目前的打卡紀錄重疊。清單已更新，請重新確認。'
      : err instanceof Error ? err.message : '操作失敗'
    dialog.value = null
  }
  finally {
    busyId.value = null
  }
  await Promise.all([load(), corrections.refreshPendingCount(enabled.value)])
}

function openDialog(kind: 'reject' | 'revoke', item: PunchCorrectionDto) {
  note.value = ''
  actionError.value = ''
  dialog.value = { kind, item }
}

async function confirmDialog() {
  const current = dialog.value
  if (!current) return
  const { id } = current.item
  await act(current.item, () => current.kind === 'reject'
    ? corrections.reject(id, note.value.trim() || undefined)
    : corrections.revoke(id))
}

function recordedText(item: PunchCorrectionDto): string {
  if (!item.recorded_clock_in) return '無打卡紀錄'
  const out = item.recorded_clock_out ? clockTime(item.recorded_clock_out, item.date) : '缺下班卡'
  return `${clockTime(item.recorded_clock_in, item.date)} – ${out}`
}

function stamp(iso: string): string {
  return iso.slice(0, 16).replace('T', ' ')
}

watch([status, () => auth.currentOrg.value?.id, enabled], () => {
  actionError.value = ''
  load()
})

if (auth.isAdmin.value) await load()
else await navigateTo('/')
</script>

<template>
  <main class="min-h-screen px-4 py-10">
    <div class="mx-auto max-w-4xl space-y-6">
      <header>
        <h1 class="text-2xl font-semibold text-slate-900">
          補打卡簽核
        </h1>
        <p class="text-sm text-slate-500">
          {{ auth.currentOrg.value?.name }}
        </p>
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
        <p class="text-sm text-slate-600">
          核准後會更新該日的出勤計算，原始打卡紀錄不會被改寫。
        </p>

        <div class="flex flex-wrap gap-2">
          <button
            v-for="s in STATUSES"
            :key="s.value"
            type="button"
            :aria-pressed="status === s.value"
            class="rounded-full border px-3 py-1 text-xs font-medium"
            :class="status === s.value
              ? 'border-slate-900 bg-slate-900 text-white'
              : 'border-slate-300 bg-white text-slate-700 hover:bg-slate-50'"
            @click="status = s.value"
          >
            {{ s.label }}
          </button>
        </div>

        <p
          v-if="actionError || loadError"
          role="alert"
          class="text-sm text-red-600"
        >
          {{ actionError || loadError }}
        </p>

        <p
          v-if="!loading && !loadError && items.length === 0"
          class="rounded-xl border border-slate-200 bg-white p-12 text-center text-sm text-slate-500"
        >
          沒有{{ statusLabel }}的申請
        </p>

        <ul class="space-y-3">
          <li
            v-for="item in items"
            :key="item.id"
            class="space-y-3 rounded-xl border border-slate-200 bg-white p-4 shadow-sm"
          >
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div>
                <p class="font-medium text-slate-900">
                  {{ item.user.display_name || '已刪除的使用者' }}
                  <span class="text-xs font-normal text-slate-500">{{ item.user.account }}</span>
                </p>
                <p class="text-sm text-slate-600">
                  {{ item.date }}（{{ weekdayLabel(item.date) }}）
                </p>
              </div>
              <div
                v-if="item.status === 'pending'"
                class="flex gap-2"
              >
                <button
                  type="button"
                  :disabled="busyId !== null"
                  class="rounded-md bg-slate-900 px-3 py-1.5 text-sm font-medium text-white hover:bg-slate-700 disabled:opacity-60"
                  @click="act(item, () => corrections.approve(item.id))"
                >
                  核准
                </button>
                <button
                  type="button"
                  :disabled="busyId !== null"
                  class="rounded-md border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-60"
                  @click="openDialog('reject', item)"
                >
                  駁回
                </button>
              </div>
              <button
                v-else-if="item.status === 'approved'"
                type="button"
                :disabled="busyId !== null"
                class="rounded-md border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-60"
                @click="openDialog('revoke', item)"
              >
                撤銷核准
              </button>
            </div>

            <dl class="grid gap-3 text-sm sm:grid-cols-2">
              <div class="rounded-md bg-slate-50 p-3">
                <dt class="text-xs text-slate-500">
                  申請時的打卡紀錄
                </dt>
                <dd class="text-slate-700">
                  {{ recordedText(item) }}
                </dd>
              </div>
              <div class="rounded-md bg-slate-50 p-3">
                <dt class="text-xs text-slate-500">
                  申請更正為
                </dt>
                <dd class="font-medium text-slate-900">
                  {{ clockTime(item.clock_in, item.date) }} – {{ clockTime(item.clock_out, item.date) }}
                </dd>
              </div>
            </dl>
            <p class="whitespace-pre-wrap break-words text-sm text-slate-700">
              理由：{{ item.reason }}
            </p>
            <p
              v-if="item.decision_note"
              class="whitespace-pre-wrap break-words text-sm text-slate-700"
            >
              駁回說明：{{ item.decision_note }}
            </p>
            <p class="text-xs text-slate-500">
              申請於 {{ stamp(item.created_at) }}
              <template v-if="item.decided_at">
                ，{{ item.status === 'rejected' ? '駁回' : '核准' }}於 {{ stamp(item.decided_at) }}（{{ item.decided_by ?? '已移除的管理員' }}）
              </template>
              <template v-if="item.revoked_at">
                ，撤銷於 {{ stamp(item.revoked_at) }}（{{ item.revoked_by ?? '已移除的管理員' }}）
              </template>
            </p>
          </li>
        </ul>

        <p
          v-if="loading"
          class="text-sm text-slate-500"
        >
          載入中…
        </p>
        <button
          v-else-if="hasMore && items.length > 0"
          type="button"
          class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50"
          @click="load(true)"
        >
          載入更多
        </button>
      </template>
    </div>

    <Teleport to="body">
      <div
        v-if="dialog"
        class="fixed inset-0 z-[1100] flex items-center justify-center bg-slate-900/40 px-4"
      >
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby="correction-dialog-title"
          class="w-full max-w-md space-y-4 rounded-xl bg-white p-6 shadow-lg"
        >
          <h2
            id="correction-dialog-title"
            class="text-lg font-semibold text-slate-900"
          >
            {{ dialog.kind === 'reject' ? '駁回補打卡申請' : '撤銷核准' }}
          </h2>
          <p class="text-sm text-slate-700">
            {{ dialog.item.user.display_name }}，{{ dialog.item.date }}
          </p>
          <label
            v-if="dialog.kind === 'reject'"
            class="block text-sm text-slate-700"
          >
            說明（可選，員工會看到）
            <textarea
              v-model="note"
              rows="3"
              :maxlength="NOTE_MAX"
              class="mt-1 w-full rounded-md border border-slate-300 px-3 py-2"
            />
          </label>
          <p
            v-else
            class="text-sm text-slate-700"
          >
            撤銷後，這一天會恢復依原始打卡紀錄計算。若已匯出該月出勤表，數字會不同。
          </p>
          <div class="flex justify-end gap-2">
            <button
              type="button"
              class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50"
              @click="dialog = null"
            >
              取消
            </button>
            <button
              type="button"
              :disabled="busyId !== null"
              class="rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-700 disabled:opacity-60"
              @click="confirmDialog"
            >
              {{ dialog.kind === 'reject' ? '確認駁回' : '確認撤銷' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </main>
</template>
