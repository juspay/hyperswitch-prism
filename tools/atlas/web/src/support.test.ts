import { describe, expect, it } from 'vitest'
import { pmState, stationState } from './support'
import type { ConnectorStation } from './types'

const cs = (c: Partial<ConnectorStation>): ConnectorStation => ({
  status: 'implemented', reason: '', ev: 'ran', src: null, http_method: 'POST', format: 'json', probe: null, pms: null,
  probe_gaps: null, state: null, pm_states: null, ...c,
})

describe('pmState', () => {
  it("reads the model's per-pm state, so a probe gap stays unknown (R36)", () => {
    const auth = cs({ pms: { Card: 'not_supported', Klarna: 'not_supported' }, probe_gaps: ['Card'],
      pm_states: { Card: 'unknown', Klarna: 'no' } })
    expect(pmState(auth, 'Card')).toBe('unknown')
    expect(pmState(auth, 'Klarna')).toBe('no')
    expect(pmState(auth, 'Paypal')).toBe('unknown') // never probed
  })
})

describe('stationState', () => {
  it("never re-derives: source implemented + probe not_supported is the model's ?, not ● (I2)", () => {
    expect(stationState(cs({ probe: 'not_supported', state: 'unknown' }), 'Card')).toBe('unknown')
    expect(stationState(cs({ probe: 'supported', state: 'works' }), 'Card')).toBe('works')
    expect(stationState(cs({ status: 'stub', state: 'no' }), 'Card')).toBe('no')
    expect(stationState(cs({ pms: { Card: 'supported' }, pm_states: { Card: 'works' } }), 'Card')).toBe('works')
    expect(stationState(undefined, 'Card')).toBe('unknown')
  })
})
