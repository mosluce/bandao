<script setup lang="ts">
import type {
  ColumnRef,
  ExternalColumnDto,
  ExternalConnectionInput,
  ExternalTableDto,
  PreviewQueryResponse,
} from '~/types/api'
import type { ColumnRole, QueryBuilderDraft } from '~/utils/queryBuilder'
import { COLUMN_ROLES, draftProblem, emptyDraft, toQueryBuilder } from '~/utils/queryBuilder'

const props = defineProps<{
  connection: ExternalConnectionInput
  connected: boolean
  tables: ExternalTableDto[]
  truncated: boolean
}>()
const emit = defineEmits<{ generated: [PreviewQueryResponse | null] }>()
const draft = defineModel<QueryBuilderDraft>({ required: true })

const externalAuth = useExternalAuth()

// --- tables ---
const MAX_VISIBLE_TABLES = 200
const search = ref('')
const matchingTables = computed(() => {
  const term = search.value.trim().toLowerCase()
  return props.tables.filter(t => `${t.schema}.${t.name}`.toLowerCase().includes(term))
})
const isSelected = (t: ExternalTableDto) => t.schema === draft.value.schema && t.name === draft.value.table
const selectedTableMissing = computed(() =>
  !!draft.value.table && props.tables.length > 0 && !props.truncated && !props.tables.some(isSelected))

function selectTable(t: ExternalTableDto) {
  if (isSelected(t)) return
  draft.value = emptyDraft(t.schema, t.name)
}

// --- columns ---
const columns = ref<ExternalColumnDto[]>([])
const columnsLoading = ref(false)
const columnsError = ref('')
let columnsSeq = 0

watch(
  [() => props.tables, () => draft.value.schema, () => draft.value.table] as const,
  async ([tables, schema, table]) => {
    const seq = ++columnsSeq
    columns.value = []
    columnsError.value = ''
    columnsLoading.value = false
    if (!tables.length || !table || selectedTableMissing.value) return
    columnsLoading.value = true
    try {
      const result = await externalAuth.listColumns(props.connection, schema, table)
      if (seq !== columnsSeq) return
      columns.value = result.items
      if (!result.connected) columnsError.value = result.error ?? '讀取欄位失敗'
      else if (!result.items.length) columnsError.value = '讀不到這個資料表的欄位，請確認連線帳號的權限'
    }
    catch (err) {
      if (seq === columnsSeq) columnsError.value = err instanceof Error ? err.message : '讀取欄位失敗'
    }
    finally {
      if (seq === columnsSeq) columnsLoading.value = false
    }
  },
  { immediate: true },
)

const usedColumns = computed<ColumnRef[]>(() => {
  const used = [
    ...COLUMN_ROLES.map(({ role }) => draft.value[role]),
    ...draft.value.filters.map(f => f.column),
  ].filter(c => c !== null)
  return used.filter((c, i) => used.findIndex(o => o.name === c.name) === i)
})
/** Before connecting, a saved selection is shown from its own stored columns. */
const visibleColumns = computed<ExternalColumnDto[]>(() => columns.value.length
  ? columns.value
  : usedColumns.value.map(c => ({ ...c, nullable: false, identity: true, filterable: true })))
const filterColumns = computed(() => visibleColumns.value.filter(c => c.filterable))
const missingColumns = computed(() => columns.value.length
  ? usedColumns.value.filter(c => !columns.value.some(o => o.name === c.name)).map(c => c.name)
  : [])

function toggleRole(role: ColumnRole, column: ColumnRef) {
  const next = draft.value[role]?.name === column.name
    ? null
    : { name: column.name, data_type: column.data_type }
  draft.value = { ...draft.value, [role]: next }
}

// --- preview ---
const problem = computed(() => draftProblem(draft.value))
const preview = ref<PreviewQueryResponse | null>(null)
const previewError = ref('')
let previewSeq = 0
let previewTimer: ReturnType<typeof setTimeout> | undefined

function setPreview(next: PreviewQueryResponse | null) {
  preview.value = next
  emit('generated', next)
}

watch(draft, () => {
  const seq = ++previewSeq
  clearTimeout(previewTimer)
  previewError.value = ''
  if (problem.value) {
    setPreview(null)
    return
  }
  // Keep showing the old SQL until the new one arrives, but never hand it out.
  emit('generated', null)
  previewTimer = setTimeout(async () => {
    try {
      const result = await externalAuth.previewQuery(toQueryBuilder(draft.value))
      if (seq === previewSeq) setPreview(result)
    }
    catch (err) {
      if (seq !== previewSeq) return
      setPreview(null)
      previewError.value = err instanceof Error ? err.message : '無法產生 SQL'
    }
  }, 250)
}, { immediate: true, deep: true })

onBeforeUnmount(() => {
  columnsSeq++
  previewSeq++
  clearTimeout(previewTimer)
})
</script>

<template>
  <div class="space-y-5 text-sm">
    <p v-if="!connected && !draft.table" class="rounded-md bg-slate-50 p-3 text-slate-600">
      先按「連線並讀取資料表」，就可以用點選的方式設定查詢。
    </p>

    <div v-else class="grid grid-cols-1 gap-4 md:grid-cols-[230px_minmax(0,1fr)]">
      <div class="min-w-0">
        <template v-if="tables.length">
          <input
            v-model="search"
            type="search"
            aria-label="搜尋資料表"
            placeholder="搜尋資料表…"
            class="w-full rounded border border-slate-300 px-2 py-1.5"
          >
          <div class="mt-2 max-h-80 overflow-auto rounded border border-slate-200">
            <button
              v-for="t in matchingTables.slice(0, MAX_VISIBLE_TABLES)"
              :key="`${t.schema}.${t.name}`"
              type="button"
              data-test="table"
              :aria-pressed="isSelected(t)"
              class="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left"
              :class="isSelected(t) ? 'bg-indigo-100 font-semibold text-indigo-800' : 'hover:bg-slate-50'"
              @click="selectTable(t)"
            >
              <span class="min-w-0 break-all">{{ t.schema }}.{{ t.name }}</span>
              <span v-if="t.kind === 'view'" class="shrink-0 text-xs font-normal text-slate-500">檢視表</span>
            </button>
            <p v-if="!matchingTables.length" class="p-3 text-slate-500">
              找不到符合的資料表
            </p>
          </div>
          <p v-if="matchingTables.length > MAX_VISIBLE_TABLES" class="mt-1 text-xs text-slate-500">
            還有 {{ matchingTables.length - MAX_VISIBLE_TABLES }} 個，請輸入關鍵字縮小範圍
          </p>
          <p v-if="truncated" class="mt-1 text-xs text-amber-700">
            資料表太多，只讀取前 {{ tables.length }} 個。找不到時請改用手寫 SQL。
          </p>
        </template>
        <template v-else-if="draft.table">
          <p class="font-mono text-slate-900">
            {{ draft.schema }}.{{ draft.table }}
          </p>
          <p class="mt-1 text-xs text-slate-500">
            連線後可更換資料表或欄位。
          </p>
        </template>
      </div>

      <div v-if="draft.table" class="min-w-0 space-y-3">
        <p v-if="selectedTableMissing" class="text-amber-700">
          目前的資料庫沒有 {{ draft.schema }}.{{ draft.table }}，請重新選擇。
        </p>
        <p v-if="missingColumns.length" class="text-amber-700">
          資料表已沒有這些欄位，請重新選擇：{{ missingColumns.join('、') }}
        </p>
        <p v-if="columnsLoading" class="text-slate-500">
          讀取欄位中…
        </p>
        <p v-else-if="columnsError" class="text-red-600">
          {{ columnsError }}
        </p>
        <template v-if="visibleColumns.length">
          <p class="text-xs text-slate-500">
            點選每個欄位的用途，每種用途選一個欄位。
          </p>
          <div class="max-h-96 overflow-auto rounded border border-slate-200">
            <table class="w-full text-left">
              <thead class="sticky top-0 bg-slate-50 text-xs text-slate-500">
                <tr>
                  <th class="px-3 py-2 font-medium">欄位</th>
                  <th class="px-3 py-2 font-medium">型別</th>
                  <th class="px-3 py-2 font-medium">用途</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="c in visibleColumns" :key="c.name" data-test="column" class="border-t border-slate-100">
                  <td class="px-3 py-1.5 font-mono">{{ c.name }}</td>
                  <td class="px-3 py-1.5 text-slate-500">{{ c.data_type }}</td>
                  <td class="px-3 py-1.5 sm:whitespace-nowrap">
                    <button
                      v-for="{ role, label } in COLUMN_ROLES"
                      :key="role"
                      type="button"
                      :disabled="!c.identity"
                      :aria-pressed="draft[role]?.name === c.name"
                      class="my-0.5 mr-1 rounded-full border px-2.5 py-0.5 text-xs disabled:cursor-not-allowed disabled:opacity-40"
                      :class="draft[role]?.name === c.name
                        ? 'border-indigo-700 bg-indigo-700 text-white'
                        : 'border-slate-300 text-slate-600 hover:bg-slate-50'"
                      @click="toggleRole(role, c)"
                    >
                      {{ label }}
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </template>
        <label class="flex items-center gap-2">
          <input v-model="draft.password_case_sensitive" type="checkbox" class="rounded border-slate-300">
          密碼區分大小寫
        </label>
        <p class="text-xs text-slate-500">
          點選方式只能比對明碼。密碼如果是雜湊（例如 MD5），請改用手寫 SQL。
        </p>
      </div>
    </div>

    <template v-if="draft.table">
      <div class="space-y-2">
        <h3 class="font-semibold text-slate-900">
          篩選條件
          <span class="text-xs font-normal text-slate-500">全部符合才算；登入與同步都會套用</span>
        </h3>
        <ExternalAuthQueryFilters v-model="draft.filters" :columns="filterColumns" />
      </div>

      <div class="space-y-2">
        <h3 class="font-semibold text-slate-900">
          產生的 SQL
        </h3>
        <p v-if="problem" class="text-amber-700">
          {{ problem }}
        </p>
        <p v-else-if="previewError" class="text-red-600">
          無法產生 SQL：{{ previewError }}
        </p>
        <template v-else-if="preview">
          <p class="text-xs text-slate-500">
            登入查詢
          </p>
          <pre data-test="preview-login" class="whitespace-pre-wrap break-words rounded-md bg-slate-900 p-3 font-mono text-xs text-slate-100">{{ preview.query }}</pre>
          <p class="text-xs text-slate-500">
            同步查詢
          </p>
          <pre data-test="preview-sync" class="whitespace-pre-wrap break-words rounded-md bg-slate-900 p-3 font-mono text-xs text-slate-100">{{ preview.list_query }}</pre>
        </template>
      </div>
    </template>
  </div>
</template>
