import { describe, expect, it } from 'vitest'
import { pmState } from './support'
import type { ConnectorStation } from './types'

const cs = (pms: ConnectorStation['pms'], probe_gaps: string[] | null = null): ConnectorStation => ({
  status: 'implemented', reason: '', ev: 'ran', src: null, http_method: 'POST', format: 'json', probe: null, pms, probe_gaps,
})

describe('pmState', () => {
  it('reads a probe gap as unknown, never no (R36)', () => {
    expect(pmState(cs({ Card: 'not_implemented' }, ['Card']), 'Card')).toBe('unknown')
    expect(pmState(cs({ Card: 'not_supported' }, ['Card']), 'Card')).toBe('unknown')
    expect(pmState(cs({ Card: 'supported' }, ['Card']), 'Card')).toBe('unknown')
  })
  it('maps probe statuses', () => {
    expect(pmState(cs({ Card: 'supported' }), 'Card')).toBe('works')
    expect(pmState(cs({ Card: 'not_implemented' }), 'Card')).toBe('no')
    expect(pmState(cs({ Card: 'not_supported' }), 'Card')).toBe('no')
    expect(pmState(cs({ Card: 'error' }), 'Card')).toBe('unknown')
    expect(pmState(cs({}), 'Card')).toBe('unknown')
    expect(pmState(cs(null), 'Card')).toBe('unknown')
  })
})
