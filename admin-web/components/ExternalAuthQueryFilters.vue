<script setup lang="ts">
import type { ColumnRef, FilterOp, QueryFilter } from '~/types/api'
import { OPERATOR_LABELS, columnKind, operatorsFor, splitList, takesValue } from '~/utils/queryBuilder'

const props = defineProps<{ columns: ColumnRef[] }>()
const filters = defineModel<QueryFilter[]>({ required: true })

const INPUT_TYPES = { date: 'date', datetime: 'datetime-local', time: 'time' } as const

function kindOf(filter: QueryFilter) {
  return columnKind(filter.column.data_type)
}

function inputType(filter: QueryFilter): string {
  const kind = kindOf(filter)
  if (filter.op === 'in' || !(kind in INPUT_TYPES)) return 'text'
  return INPUT_TYPES[kind as keyof typeof INPUT_TYPES]
}

function defaultValues(column: ColumnRef, op: FilterOp): string[] {
  if (!takesValue(op) || op === 'in') return []
  return [columnKind(column.data_type) === 'boolean' ? '1' : '']
}

function replace(index: number, next: QueryFilter) {
  filters.value = filters.value.map((f, i) => (i === index ? next : f))
}

function add() {
  const first = props.columns[0]
  if (!first) return
  const column = { name: first.name, data_type: first.data_type }
  filters.value = [...filters.value, { column, op: 'eq', values: defaultValues(column, 'eq') }]
}

function remove(index: number) {
  filters.value = filters.value.filter((_, i) => i !== index)
}

function setColumn(index: number, filter: QueryFilter, name: string) {
  const found = props.columns.find(c => c.name === name)
  if (!found) return
  const column = { name: found.name, data_type: found.data_type }
  if (columnKind(column.data_type) === kindOf(filter)) {
    replace(index, { ...filter, column })
    return
  }
  replace(index, { column, op: 'eq', values: defaultValues(column, 'eq') })
}

function setOperator(index: number, filter: QueryFilter, op: FilterOp) {
  // Switching between single-value operators keeps what was typed.
  const keep = takesValue(op) && op !== 'in' && filter.values.length === 1
  replace(index, { ...filter, op, values: keep ? filter.values : defaultValues(filter.column, op) })
}

function setValue(index: number, filter: QueryFilter, text: string) {
  replace(index, { ...filter, values: filter.op === 'in' ? splitList(text) : [text] })
}

/** The filter's own column stays selectable even if the table no longer has it. */
function columnOptions(filter: QueryFilter): ColumnRef[] {
  return props.columns.some(c => c.name === filter.column.name)
    ? props.columns
    : [filter.column, ...props.columns]
}
</script>

<template>
  <div class="space-y-2">
    <div
      v-for="(filter, index) in filters"
      :key="index"
      data-test="filter"
      class="grid grid-cols-1 items-center gap-2 text-sm sm:grid-cols-[1.2fr_1fr_1.2fr_auto]"
    >
      <select
        aria-label="篩選欄位"
        :value="filter.column.name"
        class="rounded border border-slate-300 px-2 py-1.5 font-mono"
        @change="setColumn(index, filter, ($event.target as HTMLSelectElement).value)"
      >
        <option v-for="c in columnOptions(filter)" :key="c.name" :value="c.name">{{ c.name }}</option>
      </select>
      <select
        aria-label="篩選方式"
        :value="filter.op"
        class="rounded border border-slate-300 px-2 py-1.5"
        @change="setOperator(index, filter, ($event.target as HTMLSelectElement).value as FilterOp)"
      >
        <option v-for="op in operatorsFor(kindOf(filter))" :key="op" :value="op">{{ OPERATOR_LABELS[op] }}</option>
      </select>
      <span v-if="!takesValue(filter.op)" />
      <select
        v-else-if="kindOf(filter) === 'boolean'"
        aria-label="篩選值"
        :value="filter.values[0]"
        class="rounded border border-slate-300 px-2 py-1.5"
        @change="setValue(index, filter, ($event.target as HTMLSelectElement).value)"
      >
        <option value="1">是 (1)</option>
        <option value="0">否 (0)</option>
      </select>
      <input
        v-else
        aria-label="篩選值"
        :type="inputType(filter)"
        :value="filter.values.join(', ')"
        :placeholder="filter.op === 'in' ? '用逗號分隔，例如 A, B' : '值'"
        class="min-w-0 rounded border border-slate-300 px-2 py-1.5 font-mono"
        @change="setValue(index, filter, ($event.target as HTMLInputElement).value)"
      >
      <button
        type="button"
        class="rounded-md border border-slate-300 px-3 py-1.5 text-slate-700 hover:bg-slate-50"
        @click="remove(index)"
      >
        移除
      </button>
    </div>
    <p v-if="filters.some(f => f.op === 'ne')" class="text-xs text-slate-500">
      「不等於」不包含空值 (NULL) 的資料。
    </p>
    <button
      type="button"
      data-test="add-filter"
      :disabled="!columns.length"
      class="rounded-md border border-slate-300 px-3 py-1.5 text-sm text-slate-700 hover:bg-slate-50 disabled:opacity-50"
      @click="add"
    >
      ＋ 新增條件
    </button>
  </div>
</template>
