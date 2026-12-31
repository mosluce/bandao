import type { ColumnRef, FilterOp, QueryBuilder, QueryFilter } from '~/types/api'

export type ColumnRole = 'account' | 'password' | 'key' | 'display'

export const COLUMN_ROLES: { role: ColumnRole, label: string }[] = [
  { role: 'account', label: '帳號' },
  { role: 'password', label: '密碼' },
  { role: 'key', label: '唯一識別' },
  { role: 'display', label: '顯示名稱' },
]

/** A `QueryBuilder` whose columns may not all be chosen yet. */
export type QueryBuilderDraft =
  Omit<QueryBuilder, ColumnRole> & Record<ColumnRole, ColumnRef | null>

export function emptyDraft(schema = '', table = ''): QueryBuilderDraft {
  return {
    schema,
    table,
    account: null,
    password: null,
    key: null,
    display: null,
    password_case_sensitive: true,
    filters: [],
  }
}

/** Deep copy, so editing never touches the org held by `useAuth`. */
export function toDraft(qb: QueryBuilder): QueryBuilderDraft {
  return JSON.parse(JSON.stringify(qb)) as QueryBuilderDraft
}

export function toQueryBuilder(draft: QueryBuilderDraft): QueryBuilder {
  const { account, password, key, display } = draft
  if (!account || !password || !key || !display) throw new Error(draftProblem(draft))
  return { ...draft, account, password, key, display }
}

export type ColumnKind = 'text' | 'number' | 'boolean' | 'date' | 'datetime' | 'time' | 'guid'

/** Only picks the operators and input control to offer; the server decides
 * which types are usable and validates every value. */
export function columnKind(dataType: string): ColumnKind {
  switch (dataType.toLowerCase()) {
    case 'bit': return 'boolean'
    case 'date': return 'date'
    case 'time': return 'time'
    case 'uniqueidentifier': return 'guid'
    case 'datetime':
    case 'datetime2':
    case 'smalldatetime':
    case 'datetimeoffset': return 'datetime'
    case 'tinyint':
    case 'smallint':
    case 'int':
    case 'bigint':
    case 'decimal':
    case 'numeric':
    case 'money':
    case 'smallmoney':
    case 'float':
    case 'real': return 'number'
    default: return 'text'
  }
}

export const OPERATOR_LABELS: Record<FilterOp, string> = {
  eq: '等於',
  ne: '不等於',
  gt: '大於',
  gte: '大於等於',
  lt: '小於',
  lte: '小於等於',
  contains: '包含',
  starts_with: '開頭為',
  in: '屬於清單',
  is_null: '為空',
  is_not_null: '不為空',
}

export function operatorsFor(kind: ColumnKind): FilterOp[] {
  switch (kind) {
    case 'boolean': return ['eq', 'ne', 'is_null', 'is_not_null']
    case 'guid': return ['eq', 'ne', 'in', 'is_null', 'is_not_null']
    case 'text': return ['eq', 'ne', 'contains', 'starts_with', 'in', 'gt', 'gte', 'lt', 'lte', 'is_null', 'is_not_null']
    default: return ['eq', 'ne', 'gt', 'gte', 'lt', 'lte', 'in', 'is_null', 'is_not_null']
  }
}

export function takesValue(op: FilterOp): boolean {
  return op !== 'is_null' && op !== 'is_not_null'
}

export function splitList(text: string): string[] {
  return text.split(/[,，、\n]/).map(v => v.trim()).filter(Boolean)
}

function filterIncomplete(filter: QueryFilter): boolean {
  if (!takesValue(filter.op)) return false
  if (filter.op === 'in') return filter.values.length === 0
  if (filter.values[0]) return false
  // Comparing text with an empty string is a legitimate condition.
  const emptyAllowed = columnKind(filter.column.data_type) === 'text'
    && (filter.op === 'eq' || filter.op === 'ne')
  return !emptyAllowed
}

/** What is still missing before SQL can be generated, or `''`. */
export function draftProblem(draft: QueryBuilderDraft): string {
  if (!draft.table) return '請選擇資料表'
  const missing = COLUMN_ROLES.filter(({ role }) => !draft[role]).map(({ label }) => label)
  if (missing.length) return `還沒選擇欄位：${missing.join('、')}`
  const incomplete = draft.filters.find(filterIncomplete)
  return incomplete ? `篩選條件「${incomplete.column.name}」還沒填值` : ''
}
