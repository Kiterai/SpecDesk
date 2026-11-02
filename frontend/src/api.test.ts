import { describe, expect, it } from 'vitest'
import { safeRedirect, PAGE_SIZE, date } from './api'
describe('navigation', () => {
  it('rejects external redirects', () => {
    for (const value of ['//evil.example', 'https://evil.example', undefined, '/login'])
      expect(safeRedirect(value)).toBe('/')
  })
  it('retains local destination', () =>
    expect(safeRedirect('/projects/abc?q=test')).toBe('/projects/abc?q=test'))
})
describe('display constants', () => {
  it('uses 18 items per page', () => expect(PAGE_SIZE).toBe(18))
  it('shows unapplied state', () => expect(date(null)).toBe('未反映'))
})
