<script setup lang="ts">
import type {
  EncryptMode,
  ExternalAuthInput,
  ExternalConnectionInput,
  ExternalTableDto,
  OrgAuthSource,
  PreviewQueryResponse,
  SyncExternalUsersResponse,
  TestLoginResponse,
} from '~/types/api'
import { ApiError } from '~/types/api'
import { draftProblem, emptyDraft, toDraft, toQueryBuilder } from '~/utils/queryBuilder'

definePageMeta({ middleware: 'auth' })

const auth = useAuth()
const externalAuth = useExternalAuth()

const currentSource = computed<OrgAuthSource>(
  () => auth.currentOrg.value?.auth_source ?? 'internal',
)

// --- form state ---
const source = ref<OrgAuthSource>('internal')
const host = ref('')
const port = ref(1433)
const database = ref('')
const username = ref('')
const password = ref('') // write-only; blank = keep stored
const encrypt = ref<EncryptMode>('optional')
const trustServerCertificate = ref(true)

const mode = ref<'builder' | 'manual'>('builder')
const draft = ref(emptyDraft())
const generated = ref<PreviewQueryResponse | null>(null)
const query = ref('')
const listQuery = ref('')
const keyCol = ref('')
const displayCol = ref('')
// The generated SQL last copied into the manual fields; while they still match
// it, switching modes may replace them without losing hand-written work.
const seededQuery = ref('')

const saving = ref(false)
const saveError = ref('')
const saved = ref(false)

// --- external structure ---
const connecting = ref(false)
const connected = ref(false)
const connectError = ref('')
const databases = ref<string[]>([])
const tables = ref<ExternalTableDto[]>([])
const tablesTruncated = ref(false)
let connectSeq = 0

// --- test-login state ---
const testAccount = ref('')
const testPassword = ref('')
const testing = ref(false)
const testResult = ref<TestLoginResponse | null>(null)
const testError = ref('')

// --- manual sync state ---
const syncing = ref(false)
const syncResult = ref<SyncExternalUsersResponse | null>(null)
const syncError = ref('')

// --- mode-switch confirmation ---
const showSwitchConfirm = ref(false)

const stored = computed(() => auth.currentOrg.value?.external_auth)
const passwordSet = computed(() => stored.value?.password_set ?? false)
const storedIsManual = computed(() => !!stored.value && !stored.value.query_builder)

/** The server only reuses the stored password for the target it belongs to. */
const needsPassword = computed(() => {
  if (password.value) return false
  const ext = stored.value
  return !ext?.password_set
    || ext.host !== host.value.trim()
    || ext.port !== Number(port.value)
    || ext.username !== username.value.trim()
})

let hydrating = false

/** Load the form from the current org's stored config (password never arrives;
 * we only learn whether one is set). */
function hydrate() {
  hydrating = true
  source.value = currentSource.value
  const ext = stored.value
  host.value = ext?.host ?? ''
  port.value = ext?.port ?? 1433
  database.value = ext?.database ?? ''
  username.value = ext?.username ?? ''
  encrypt.value = ext?.encrypt ?? 'optional'
  trustServerCertificate.value = ext?.trust_server_certificate ?? true
  query.value = ext?.query ?? ''
  listQuery.value = ext?.list_query ?? ''
  keyCol.value = ext?.key_col ?? ''
  displayCol.value = ext?.display_col ?? ''
  mode.value = storedIsManual.value ? 'manual' : 'builder'
  draft.value = ext?.query_builder ? toDraft(ext.query_builder) : emptyDraft()
  seededQuery.value = ext?.query_builder ? ext.query : ''
  password.value = ''
  hydrating = false
}

function disconnect() {
  connectSeq++
  connecting.value = false
  connected.value = false
  connectError.value = ''
  databases.value = []
  tables.value = []
  tablesTruncated.value = false
}

watch(() => auth.currentOrg.value?.id, () => {
  generated.value = null
  hydrate()
  disconnect()
}, { immediate: true })

// Columns of another server must not be mixed into this selection. Saving
// blanks the password without changing the target, so hydration is exempt.
watch([host, port, username, password, encrypt, trustServerCertificate], () => {
  if (!hydrating) disconnect()
}, { flush: 'sync' })

const connection = computed<ExternalConnectionInput>(() => ({
  driver: 'mssql',
  host: host.value.trim(),
  port: Number(port.value),
  database: database.value.trim(),
  username: username.value.trim(),
  // Omit when blank so the stored password is preserved.
  ...(password.value ? { password: password.value } : {}),
  encrypt: encrypt.value,
  trust_server_certificate: trustServerCertificate.value,
}))

async function connect() {
  disconnect()
  if (!host.value.trim() || !username.value.trim()) {
    connectError.value = '請先填主機和連線帳號'
    return
  }
  if (needsPassword.value) {
    connectError.value = '請輸入連線密碼'
    return
  }
  const seq = connectSeq
  connecting.value = true
  try {
    const result = await externalAuth.listDatabases(connection.value)
    if (seq !== connectSeq) return
    if (!result.connected) {
      connectError.value = result.error ?? '連線失敗'
      return
    }
    databases.value = result.items
    connected.value = true
    if (database.value.trim()) await loadTables()
  }
  catch (err) {
    if (seq === connectSeq) connectError.value = err instanceof Error ? err.message : '連線失敗'
  }
  finally {
    if (seq === connectSeq) connecting.value = false
  }
}

async function loadTables() {
  const seq = ++connectSeq
  tables.value = []
  tablesTruncated.value = false
  connectError.value = ''
  if (!database.value) return
  connecting.value = true
  try {
    const result = await externalAuth.listTables(connection.value)
    if (seq !== connectSeq) return
    tables.value = result.items
    tablesTruncated.value = result.truncated
    if (!result.connected) connectError.value = result.error ?? '讀取資料表失敗'
    else if (!result.items.length) connectError.value = '這個資料庫沒有可讀取的資料表，請確認連線帳號的權限'
  }
  catch (err) {
    if (seq === connectSeq) connectError.value = err instanceof Error ? err.message : '讀取資料表失敗'
  }
  finally {
    if (seq === connectSeq) connecting.value = false
  }
}

async function setMode(next: 'builder' | 'manual') {
  const replaceable = !query.value || query.value === seededQuery.value
  if (next === 'manual' && mode.value === 'builder' && replaceable && !draftProblem(draft.value)) {
    try {
      const sql = generated.value ?? await externalAuth.previewQuery(toQueryBuilder(draft.value))
      query.value = sql.query
      listQuery.value = sql.list_query
      keyCol.value = sql.key_col
      displayCol.value = sql.display_col
      seededQuery.value = sql.query
    }
    catch {
      // The builder already shows why this selection has no SQL.
    }
  }
  mode.value = next
}

/** Why the form can't be submitted yet, or `''`. */
function formProblem(): string {
  if (!host.value.trim() || !username.value.trim()) return '請先填主機和連線帳號'
  if (needsPassword.value) return '請輸入連線密碼'
  if (!database.value.trim()) return '請選擇資料庫'
  return mode.value === 'builder' ? draftProblem(draft.value) : ''
}

function buildInput(): ExternalAuthInput {
  if (mode.value === 'builder') {
    return { ...connection.value, query_builder: toQueryBuilder(draft.value) }
  }
  return {
    ...connection.value,
    query: query.value.trim(),
    ...(listQuery.value.trim() ? { list_query: listQuery.value.trim() } : {}),
    key_col: keyCol.value.trim(),
    display_col: displayCol.value.trim(),
  }
}

const resultKeyCol = computed(() => mode.value === 'builder' ? generated.value?.key_col : keyCol.value)
const resultDisplayCol = computed(() => mode.value === 'builder' ? generated.value?.display_col : displayCol.value)

function onSaveClick() {
  saveError.value = ''
  saved.value = false
  if (source.value === 'external_db') {
    saveError.value = formProblem()
    if (saveError.value) return
  }
  // Switching auth source locks out the current set of users — confirm first.
  if (source.value !== currentSource.value) {
    showSwitchConfirm.value = true
    return
  }
  void save()
}

async function save() {
  showSwitchConfirm.value = false
  saving.value = true
  saveError.value = ''
  try {
    await externalAuth.configure({
      auth_source: source.value,
      external_auth: source.value === 'external_db' ? buildInput() : undefined,
    })
    await auth.refresh()
    hydrate()
    saved.value = true
  }
  catch (err) {
    if (err instanceof ApiError) {
      saveError.value = err.code === 'FORBIDDEN'
        ? '只有管理員可以變更驗證設定'
        : err.code === 'VALIDATION'
          ? `設定無效：${err.message}`
          : err.message
    }
    else {
      saveError.value = err instanceof Error ? err.message : '儲存失敗'
    }
  }
  finally {
    saving.value = false
  }
}

async function runTestLogin() {
  testResult.value = null
  testError.value = formProblem()
  if (testError.value) return
  testing.value = true
  try {
    testResult.value = await externalAuth.testLogin({
      external_auth: buildInput(),
      test_account: testAccount.value,
      test_password: testPassword.value,
    })
  }
  catch (err) {
    testError.value = err instanceof Error ? err.message : '測試失敗'
  }
  finally {
    testing.value = false
  }
}

async function runSync() {
  syncError.value = ''
  syncResult.value = null
  syncing.value = true
  try {
    syncResult.value = await externalAuth.sync()
  }
  catch (err) {
    if (err instanceof ApiError) {
      syncError.value = err.code === 'EXTERNAL_AUTH_NOT_ENABLED'
        ? '目前不是「外部資料庫」驗證模式'
        : err.code === 'VALIDATION'
          ? '尚未設定同步查詢'
          : err.message
    }
    else {
      syncError.value = err instanceof Error ? err.message : '同步失敗'
    }
  }
  finally {
    syncing.value = false
  }
}

const switchWarning = computed(() => {
  if (source.value === 'external_db') {
    return '切換到「外部資料庫」後，目前以內建帳號登入的 App 使用者將無法登入（資料與打卡歷史保留，切回即可恢復）。'
  }
  return '切回「內建」後，曾以外部帳號登入的使用者將無法登入（他們的密碼在外部系統）。內建帳號會恢復可登入。'
})
</script>

<template>
  <div class="mx-auto max-w-4xl space-y-6 p-6">
    <div>
      <h1 class="text-2xl font-semibold text-slate-900">
        驗證來源
      </h1>
      <p class="text-sm text-slate-500">
        設定 App 使用者登入時，帳號密碼要用內建資料庫還是你的外部系統（MSSQL）驗證。
      </p>
    </div>

    <div
      v-if="!auth.isAdmin.value"
      class="rounded-xl border border-amber-200 bg-amber-50 p-6 text-sm text-amber-800"
    >
      只有管理員可以檢視或變更驗證設定。
    </div>

    <template v-else>
      <section class="rounded-xl border border-slate-200 bg-white p-6 shadow-sm space-y-5">
        <div class="space-y-2">
          <label class="flex items-start gap-3">
            <input v-model="source" type="radio" value="internal" class="mt-1">
            <span>
              <span class="font-medium text-slate-900">內建</span>
              <span class="block text-xs text-slate-500">系統管理帳號 + 一次性初始密碼。</span>
            </span>
          </label>
          <label class="flex items-start gap-3">
            <input v-model="source" type="radio" value="external_db" class="mt-1">
            <span>
              <span class="font-medium text-slate-900">外部資料庫</span>
              <span class="block text-xs text-slate-500">用你自己的 MSSQL 帳號系統驗證。</span>
            </span>
          </label>
        </div>

        <div v-if="source === 'external_db'" class="space-y-4 border-t border-slate-100 pt-4">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label class="text-sm">
              <span class="mb-1 block text-slate-600">資料庫類型</span>
              <input value="MSSQL" disabled class="w-full rounded border border-slate-200 bg-slate-50 px-2 py-1.5 text-slate-500">
            </label>
            <label class="text-sm">
              <span class="mb-1 block text-slate-600">連接埠</span>
              <input v-model.number="port" type="number" class="w-full rounded border border-slate-300 px-2 py-1.5">
            </label>
            <label class="text-sm sm:col-span-2">
              <span class="mb-1 block text-slate-600">主機</span>
              <input v-model="host" type="text" placeholder="10.0.1.20" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono">
            </label>
            <label class="text-sm">
              <span class="mb-1 block text-slate-600">資料庫</span>
              <select
                v-if="databases.length"
                v-model="database"
                data-test="database"
                class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono"
                @change="loadTables"
              >
                <option value="" disabled>請選擇</option>
                <option v-if="database && !databases.includes(database)" :value="database">{{ database }}</option>
                <option v-for="name in databases" :key="name" :value="name">{{ name }}</option>
              </select>
              <input
                v-else
                v-model="database"
                type="text"
                placeholder="連線後可選擇"
                class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono"
              >
            </label>
            <label class="text-sm">
              <span class="mb-1 block text-slate-600">連線帳號</span>
              <input v-model="username" type="text" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono">
            </label>
            <label class="text-sm sm:col-span-2">
              <span class="mb-1 block text-slate-600">
                連線密碼
                <span v-if="passwordSet && !needsPassword" class="text-xs text-slate-400">（已設定；留空表示不變更）</span>
                <span v-else-if="passwordSet" class="text-xs text-amber-700">（主機、連接埠或帳號已變更，請重新輸入）</span>
              </span>
              <input
                v-model="password"
                type="password"
                autocomplete="new-password"
                :placeholder="passwordSet && !needsPassword ? '●●●●●●●●' : ''"
                class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono"
              >
            </label>
            <label class="text-sm">
              <span class="mb-1 block text-slate-600">加密 (Encrypt)</span>
              <select v-model="encrypt" class="w-full rounded border border-slate-300 px-2 py-1.5">
                <option value="off">關閉 (off)</option>
                <option value="optional">選用 (optional)</option>
                <option value="required">強制 (required)</option>
              </select>
            </label>
            <label class="flex items-center gap-2 text-sm sm:col-span-1">
              <input v-model="trustServerCertificate" type="checkbox" class="rounded border-slate-300">
              <span class="text-slate-600">信任伺服器憑證</span>
            </label>
            <p class="text-xs text-slate-400 sm:col-span-2">
              舊版地端 MSSQL 常不支援 TLS，連不上時可將加密設為「選用」或「關閉」。憑證為自簽時勾選「信任伺服器憑證」。
            </p>
          </div>

          <div class="flex flex-wrap items-center gap-3">
            <button
              type="button"
              data-test="connect"
              :disabled="connecting"
              class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-60"
              @click="connect"
            >
              {{ connecting ? '讀取中…' : connected ? '重新連線' : '連線並讀取資料表' }}
            </button>
            <p v-if="connectError" class="text-sm text-red-600" role="alert">
              {{ connectError }}
            </p>
            <p v-else-if="connected && !connecting" class="text-sm text-green-700">
              ✓ 已連線{{ database ? `，讀到 ${tables.length} 個資料表` : '，請選擇資料庫' }}
            </p>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2 border-t border-slate-100 pt-4">
            <h2 class="font-semibold text-slate-900">
              查詢設定
            </h2>
            <div class="inline-flex overflow-hidden rounded-md border border-slate-300 text-sm">
              <button
                v-for="[value, label] in ([['builder', '點選'], ['manual', '手寫 SQL']] as const)"
                :key="value"
                type="button"
                :data-test="`mode-${value}`"
                :aria-pressed="mode === value"
                class="px-3 py-1.5"
                :class="mode === value ? 'bg-slate-900 text-white' : 'bg-white text-slate-700 hover:bg-slate-50'"
                @click="setMode(value)"
              >
                {{ label }}
              </button>
            </div>
          </div>

          <template v-if="mode === 'builder'">
            <p v-if="storedIsManual" class="rounded-md border border-amber-200 bg-amber-50 p-3 text-sm text-amber-800">
              目前使用手寫 SQL，無法轉成點選設定，需要重新選擇。儲存後會取代手寫的內容。
            </p>
            <ExternalAuthQueryBuilder
              v-model="draft"
              :connection="connection"
              :connected="connected"
              :tables="tables"
              :truncated="tablesTruncated"
              @generated="generated = $event"
            />
          </template>

          <template v-else>
            <label class="block text-sm">
              <span class="mb-1 block text-slate-600">驗證查詢（用 <code>@account</code> / <code>@password</code> 當佔位符）</span>
              <textarea v-model="query" rows="6" data-test="manual-query" placeholder="SELECT emp_id, name FROM staff WHERE acct = @account AND pwd = @password" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono text-xs" />
            </label>

            <label class="block text-sm">
              <span class="mb-1 block text-slate-600">同步查詢（列出所有使用者；不含 <code>@account</code> / <code>@password</code> 佔位符，留空表示不啟用手動同步）</span>
              <textarea v-model="listQuery" rows="4" placeholder="SELECT emp_id, name FROM staff" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono text-xs" />
            </label>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <label class="text-sm">
                <span class="mb-1 block text-slate-600">唯一識別欄</span>
                <input v-model="keyCol" type="text" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono">
              </label>
              <label class="text-sm">
                <span class="mb-1 block text-slate-600">顯示名稱欄</span>
                <input v-model="displayCol" type="text" class="w-full rounded border border-slate-300 px-2 py-1.5 font-mono">
              </label>
            </div>
          </template>
        </div>

        <div v-if="saveError" class="text-sm text-red-600">
          {{ saveError }}
        </div>
        <div v-if="saved" class="text-sm text-green-700">
          已儲存。
        </div>

        <div class="flex justify-end">
          <button
            type="button"
            :disabled="saving"
            class="rounded-md bg-slate-900 px-4 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-60"
            @click="onSaveClick"
          >
            {{ saving ? '儲存中…' : '儲存驗證設定' }}
          </button>
        </div>
      </section>

      <!-- Test-login (dry-run) -->
      <section
        v-if="source === 'external_db'"
        class="rounded-xl border border-slate-200 bg-white p-6 shadow-sm space-y-4"
      >
        <div>
          <h2 class="text-lg font-semibold text-slate-900">
            試登入
          </h2>
          <p class="text-sm text-slate-500">
            用一組真實帳密實際連線測試，不會建立 session 或使用者。
          </p>
        </div>
        <div class="flex flex-wrap items-end gap-3">
          <label class="text-sm">
            <span class="mb-1 block text-slate-600">測試帳號</span>
            <input v-model="testAccount" type="text" class="rounded border border-slate-300 px-2 py-1.5 font-mono">
          </label>
          <label class="text-sm">
            <span class="mb-1 block text-slate-600">測試密碼</span>
            <input v-model="testPassword" type="password" autocomplete="off" class="rounded border border-slate-300 px-2 py-1.5 font-mono">
          </label>
          <button
            type="button"
            :disabled="testing"
            class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-60"
            @click="runTestLogin"
          >
            {{ testing ? '測試中…' : '試登入' }}
          </button>
        </div>

        <div v-if="testError" class="text-sm text-red-600">
          {{ testError }}
        </div>
        <div
          v-else-if="testResult"
          class="rounded-md border p-3 text-sm"
          :class="testResult.connected
            ? (testResult.matched ? 'border-green-200 bg-green-50' : 'border-amber-200 bg-amber-50')
            : 'border-red-200 bg-red-50'"
        >
          <template v-if="!testResult.connected">
            <p class="font-medium text-red-700">
              連線 / 設定有問題
            </p>
            <p class="text-red-600">
              {{ testResult.error }}
            </p>
          </template>
          <template v-else-if="testResult.matched">
            <p class="font-medium text-green-700">
              ✓ 連線成功，查詢回傳 1 筆
            </p>
            <p class="text-slate-700">
              唯一識別 <code>{{ resultKeyCol }}</code> = <strong>{{ testResult.external_key }}</strong>
            </p>
            <p class="text-slate-700">
              顯示名稱 <code>{{ resultDisplayCol }}</code> = <strong>{{ testResult.display_name }}</strong>
            </p>
          </template>
          <template v-else>
            <p class="font-medium text-amber-800">
              連線成功，但這組帳密查不到資料
            </p>
            <p class="text-amber-700">
              確認測試帳密正確，或檢查查詢的帳號 / 密碼欄位。
            </p>
          </template>
        </div>
      </section>

      <!-- Manual sync -->
      <section
        v-if="currentSource === 'external_db'"
        class="rounded-xl border border-slate-200 bg-white p-6 shadow-sm space-y-4"
      >
        <div>
          <h2 class="text-lg font-semibold text-slate-900">
            同步使用者名單
          </h2>
          <p class="text-sm text-slate-500">
            用「同步查詢」把外部資料庫的使用者名單整批新增/更新到 App 使用者清單，不會停用清單中原有、但這次沒同步到的使用者。
          </p>
        </div>
        <div>
          <button
            type="button"
            :disabled="syncing"
            class="rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-60"
            @click="runSync"
          >
            {{ syncing ? '同步中…' : '同步使用者名單' }}
          </button>
        </div>

        <div v-if="syncError" class="text-sm text-red-600">
          {{ syncError }}
        </div>
        <div v-else-if="syncResult" class="rounded-md border border-slate-200 bg-slate-50 p-3 text-sm space-y-2">
          <p class="text-slate-700">
            共 {{ syncResult.total_rows }} 筆，新增 <strong>{{ syncResult.created }}</strong> 筆、更新 <strong>{{ syncResult.updated }}</strong> 筆
            <template v-if="syncResult.skipped.length">
              、略過 <strong>{{ syncResult.skipped.length }}</strong> 筆
            </template>
          </p>
          <ul v-if="syncResult.skipped.length" class="list-disc space-y-1 pl-5 text-xs text-amber-700">
            <li v-for="row in syncResult.skipped" :key="row.row_index">
              第 {{ row.row_index + 1 }} 筆：{{ row.reason }}
            </li>
          </ul>
        </div>
      </section>
    </template>

    <!-- Mode-switch confirmation -->
    <div
      v-if="showSwitchConfirm"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4"
    >
      <div class="w-full max-w-md rounded-xl bg-white p-6 shadow-xl space-y-4">
        <h3 class="text-lg font-semibold text-slate-900">
          確認切換驗證方式
        </h3>
        <p class="text-sm text-slate-600">
          {{ switchWarning }}
        </p>
        <div class="flex justify-end gap-2">
          <button
            type="button"
            class="rounded-md border border-slate-300 px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50"
            @click="showSwitchConfirm = false"
          >
            取消
          </button>
          <button
            type="button"
            :disabled="saving"
            class="rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-60"
            @click="save"
          >
            確定切換
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
