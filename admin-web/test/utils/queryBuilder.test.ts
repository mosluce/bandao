import { describe, expect, it } from 'vitest'

import type { QueryFilter } from '~/types/api'
import { draftProblem, emptyDraft, operatorsFor, splitList, toQueryBuilder } from '~/utils/queryBuilder'

const text = { name: 'C', data_type: 'varchar' }

function completeDraft(filters: QueryFilter[] = []) {
  return { ...emptyDraft('dbo', 'STAFF'), account: text, password: text, key: text, display: text, filters }
}

describe('draftProblem', () => {
  it('names what is missing, in order', () => {
    expect(draftProblem(emptyDraft())).toBe('請選擇資料表')
    expect(draftProblem({ ...completeDraft(), password: null, display: null }))
      .toBe('還沒選擇欄位：密碼、顯示名稱')
    expect(draftProblem(completeDraft())).toBe('')
  })

  it('requires values except for null checks and empty-text comparison', () => {
    const num = { name: 'N', data_type: 'int' }
    const problem = (f: QueryFilter) => draftProblem(completeDraft([f]))
    expect(problem({ column: num, op: 'eq', values: [''] })).toContain('N')
    expect(problem({ column: text, op: 'contains', values: [''] })).toContain('C')
    expect(problem({ column: text, op: 'in', values: [] })).toContain('C')
    expect(problem({ column: text, op: 'eq', values: [''] })).toBe('')
    expect(problem({ column: num, op: 'is_null', values: [] })).toBe('')
  })
})

it('refuses to build a request from an incomplete draft', () => {
  expect(() => toQueryBuilder(emptyDraft())).toThrow()
})

it('offers text matching only for text columns', () => {
  expect(operatorsFor('text')).toContain('contains')
  expect(operatorsFor('number')).not.toContain('contains')
  expect(operatorsFor('boolean')).not.toContain('in')
})

it('splits lists on Western and Chinese separators', () => {
  expect(splitList('A, B，C、D,,')).toEqual(['A', 'B', 'C', 'D'])
})
