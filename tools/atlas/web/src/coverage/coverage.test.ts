import { describe, expect, it } from 'vitest'
import type { Atlas, Connector, ConnectorStation, PaymentType, SupportState } from '../types'
import { coverageMatrix, familyCoverage, familyState } from './coverage'

const SRC = { file: 'x', line: 1 }
const type = (id: string, pms: string[]): PaymentType => ({
  id, name: id, family: 'one_time', steps: [], side_steps: [], pms, base: null, guest: true,
  signal: { identifiers: [], station: 'PaymentService.Authorize', missing: 'same' }, derived_from: null, patch: {},
  patch_station: 'PaymentService.Authorize', verified_by: { regression: [], e2e: [] }, note: '', named: true, ev: 'declared',
})
// Authorize as the model emits it: per-pm states, a probe gap already "unknown"
const auth = (pm_states: ConnectorStation['pm_states']): ConnectorStation => ({
  status: 'implemented', reason: '', ev: 'ran', src: null, http_method: 'POST', format: 'json', probe: null, pms: {},
  probe_gaps: null, state: null, pm_states,
})
const connector = (id: string, support: Record<string, Record<string, SupportState>>, c: Partial<Connector> = {}): Connector => ({
  id, name: id.toUpperCase(), kind: 'payment', authenticator: false, src: SRC,
  auth: { scheme: 'unknown', header: null, template: null, ev: 'inferred', evidence: '' }, auth_src: null, formats: [],
  base_urls: {}, base_url_srcs: {}, credentials: null, pre_steps: [], pre_steps_conditional: [], pre_steps_src: {},
  webhooks: {}, webhooks_src: {}, supported_suites: [], stations: {}, signals: {}, support, reasons: {},
  type_steps: {}, summary: { works: 0, same: 0, no: 0, unknown: 0 }, ...c,
})

const atlas = {
  payment_types: [type('auto', ['Card']), type('wallet', ['ApplePay', 'GooglePay'])],
  pm_families: [
    { id: 'card', label: 'Card', pms: [{ id: 'Card', label: 'Card' }] },
    { id: 'wallet', label: 'Wallet', pms: [{ id: 'ApplePay', label: 'Apple Pay' }, { id: 'GooglePay', label: 'Google Pay' }] },
  ],
  connectors: [
    connector('bravo', { auto: { Card: 'no' }, wallet: { ApplePay: 'works', GooglePay: 'no' } },
      { stations: { 'PaymentService.Authorize': auth({ Card: 'no', ApplePay: 'works' }) } }),
    connector('alpha', { auto: { Card: 'works' }, wallet: { ApplePay: 'unknown', GooglePay: 'works' } },
      { stations: { 'PaymentService.Authorize': auth({ Card: 'works', ApplePay: 'unknown' }) } }),
    connector('charlie', { auto: { Card: 'works' }, wallet: { ApplePay: 'works', GooglePay: 'works' } },
      { stations: { 'PaymentService.Authorize': auth({ Card: 'works', GooglePay: 'works' }) } }),
    connector('netcetera', {}, { authenticator: true, kind: 'authenticator' }),
  ],
} as unknown as Atlas

describe('coverageMatrix', () => {
  it('totals equal the hand count', () => {
    const m = coverageMatrix(atlas, 'Card', 'name')
    expect(m.totals.auto).toEqual({ works: 2, same: 0, no: 1, unknown: 0 })
    // wallet has no Card, so it is judged at its first pm, ApplePay
    expect(m.totals.wallet).toEqual({ works: 2, same: 0, no: 0, unknown: 1 })
  })
  it('falls back to the type\'s first pm when it lacks the selected pm', () => {
    const m = coverageMatrix(atlas, 'Card', 'name')
    expect(m.pmFor('wallet')).toBe('ApplePay')
    expect(m.cell('wallet', 'alpha')).toBe('unknown')
    expect(coverageMatrix(atlas, 'GooglePay', 'name').cell('wallet', 'alpha')).toBe('works')
    expect(coverageMatrix(atlas, 'GooglePay', 'name').pmFor('auto')).toBe('Card')
  })
  it('sorts by works count, most first, ties by name', () => {
    expect(coverageMatrix(atlas, 'Card', 'works').connectors.map(c => c.id)).toEqual(['charlie', 'alpha', 'bravo'])
    expect(coverageMatrix(atlas, 'Card', 'name').connectors.map(c => c.id)).toEqual(['alpha', 'bravo', 'charlie'])
  })
  it('excludes authenticators', () => {
    const m = coverageMatrix(atlas, 'Card', 'name')
    expect(m.connectors.map(c => c.id)).not.toContain('netcetera')
    expect(m.authenticators.map(c => c.id)).toEqual(['netcetera'])
  })
})

describe('familyCoverage', () => {
  it('counts connectors whose Authorize probe works for >= 1 pm in the family; a probe gap never counts', () => {
    expect(familyCoverage(atlas)).toEqual([
      { id: 'card', label: 'Card', count: 2, of: 3 },
      { id: 'wallet', label: 'Wallet', count: 2, of: 3 },
    ])
  })
})

describe('familyState', () => {
  it('reads a family whose only probed pm is a probe gap as unknown, never no', () => {
    expect(familyState(atlas.connectors[1], atlas.pm_families[1])).toBe('unknown') // alpha: ApplePay gap, GooglePay unprobed
    expect(familyState(atlas.connectors[2], atlas.pm_families[1])).toBe('works')
    expect(familyState(atlas.connectors[0], atlas.pm_families[0])).toBe('no') // bravo: Card not_implemented
  })
})
