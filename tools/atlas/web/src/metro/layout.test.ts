import { describe, expect, it } from 'vitest'
import type { Atlas, Connector, ConnectorStation, PaymentType, PhaseId, Station } from '../types'
import { BAND_H, COL_W, FAMILY_GAP, PHASE_GAP, ROW_H, layoutMetro } from './layout'

const SRC = { file: 'x.proto', line: 1 }
const station = (id: string, phase: PhaseId): Station => ({
  id, label: id.split('.')[1], phase, flow_key: id, marker: null, aliases: [], request: '', response: '', description: '',
  ev: 'declared', src: SRC, request_src: SRC, tests: { suite: null, scenarios: [] },
})
const type = (id: string, family: PaymentType['family'], steps: string[], side_steps: string[] = []): PaymentType => ({
  id, name: id, family, steps: steps.map(station => ({ station })), side_steps, pms: ['Card'], base: null, guest: true,
  signal: { identifiers: [], station: 'PaymentService.Authorize', missing: 'same' }, derived_from: null, patch: {},
  patch_station: 'PaymentService.Authorize', verified_by: { regression: [], e2e: [] }, note: '', named: true, ev: 'declared',
})
// A station as the model emits it: pm_states for a pm-aware one, else one state
const at = (status: ConnectorStation['status'], pm_states: ConnectorStation['pm_states'] = null): ConnectorStation => ({
  status, reason: '', ev: 'ran', src: null, http_method: 'POST', format: 'json', probe: null, pms: pm_states && {},
  probe_gaps: null, pm_states, state: pm_states ? null : status === 'implemented' ? 'works' : 'no',
})
const connector = (id: string, c: Partial<Connector>): Connector => ({
  id, name: id, kind: 'payment', authenticator: false, src: SRC,
  auth: { scheme: 'unknown', header: null, template: null, ev: 'inferred', evidence: '' }, auth_src: null, formats: [],
  base_urls: {}, base_url_srcs: {}, credentials: null, pre_steps: [], pre_steps_conditional: [], pre_steps_src: {},
  webhooks: {}, webhooks_src: {}, supported_suites: [], stations: {}, signals: {}, support: {}, reasons: {},
  type_steps: {}, summary: { works: 0, same: 0, no: 0, unknown: 0 }, ...c,
})

const AUTH = 'PaymentService.Authorize'
const CAPTURE = 'PaymentService.Capture'
const SIGN_IN = 'MerchantAuthenticationService.CreateServerAuthenticationToken'

const atlas: Atlas = {
  schema: 1,
  build: { commit: '', short: '', branch: '', built_at: '', dirty: false, behind: 0, ahead: 0, repo_url: '' },
  phases: (['sign_in', 'client', 'setup', 'authenticate', 'pay', 'adjust', 'follow_up', 'events', 'other'] as const)
    .map(id => ({ id, label: id })),
  stations: [
    station(SIGN_IN, 'sign_in'),
    station('MerchantAuthenticationService.CreateServerSessionAuthenticationToken', 'sign_in'),
    station(AUTH, 'pay'),
    station(CAPTURE, 'adjust'),
    station('PaymentService.Refund', 'follow_up'),
    station('DisputeService.Defend', 'other'),
  ],
  side_steps: [{ id: 'challenge_3ds', label: '3DS challenge' }],
  families: [{ id: 'one_time', label: 'One-time' }, { id: 'authentication', label: 'Authentication' }],
  payment_types: [
    type('auto', 'one_time', [AUTH]),
    type('manual', 'one_time', [AUTH, CAPTURE]),
    type('threeds', 'authentication', [AUTH, CAPTURE], ['challenge_3ds']),
  ],
  discovered: [{ id: 'flag:x', label: 'x', kind: 'flag', station: AUTH, src: SRC, ev: 'declared' }],
  pm_families: [],
  connectors: [
    connector('alpha', {
      stations: { [AUTH]: at('implemented', { Card: 'works' }), [CAPTURE]: at('stub') },
      support: { auto: { Card: 'works' }, manual: { Card: 'no' }, threeds: { Card: 'same' } },
      reasons: {
        auto: { Card: { text: '', station: null, ev: 'ran', src: null } },
        manual: { Card: { text: 'Capture: stub', station: CAPTURE, ev: 'ran', src: null } },
        threeds: { Card: { text: 'not read', station: AUTH, ev: 'ran', src: null } },
      },
      type_steps: { auto: [AUTH], manual: [AUTH, CAPTURE], threeds: [AUTH, CAPTURE] },
    }),
    connector('beta', {
      stations: { [AUTH]: at('stub') },
      support: { auto: { Card: 'no' }, manual: { Card: 'no' }, threeds: { Card: 'no' } },
      reasons: {
        auto: { Card: { text: 'stub', station: AUTH, ev: 'ran', src: null } },
        manual: { Card: { text: 'stub', station: AUTH, ev: 'ran', src: null } },
        threeds: { Card: { text: 'stub', station: AUTH, ev: 'ran', src: null } },
      },
      type_steps: { auto: [AUTH], manual: [AUTH, CAPTURE], threeds: [AUTH, CAPTURE] },
    }),
  ],
  warnings: [],
}

const base = { pm: 'Card', showDiscovered: false }
const mark = (l: ReturnType<typeof layoutMetro>, typeId: string, s: string) =>
  l.marks.find(m => m.typeId === typeId && m.station === s)

describe('layoutMetro', () => {
  it('orders columns by station order and gaps phases', () => {
    const l = layoutMetro(atlas, base)
    expect(l.columns.map(c => c.station)).toEqual([SIGN_IN, atlas.stations[1].id, AUTH, CAPTURE, 'PaymentService.Refund'])
    expect(l.columns[1].x - l.columns[0].x).toBe(COL_W)
    expect(l.columns[2].x - l.columns[1].x).toBe(COL_W + 4 * PHASE_GAP) // sign_in is phase 0, pay is phase 4
  })

  it('puts a family gap between families', () => {
    const l = layoutMetro(atlas, base)
    expect(l.rows[1].y - l.rows[0].y).toBe(ROW_H)
    expect(l.rows[2].y - l.rows[1].y).toBe(ROW_H + FAMILY_GAP)
  })

  it("marks the first failing step 'no' for a connector", () => {
    const l = layoutMetro(atlas, { ...base, connector: 'alpha' })
    expect(mark(l, 'manual', CAPTURE)?.state).toBe('no')
    expect(mark(l, 'auto', AUTH)?.state).toBe('works')
    const b = layoutMetro(atlas, { ...base, connector: 'beta' })
    expect(mark(b, 'manual', AUTH)?.state).toBe('no')
    expect(mark(b, 'manual', CAPTURE)?.state).toBeUndefined()
  })

  it('mutes only the steps after a ✕, never the ones before it (I6)', () => {
    const l = layoutMetro(atlas, { ...base, connector: 'alpha' }) // alpha manual: Authorize ran, ✕ at Capture
    expect(mark(l, 'manual', AUTH)).toMatchObject({ state: undefined, muted: false })
    expect(mark(l, 'manual', CAPTURE)).toMatchObject({ state: 'no', muted: false })
    const b = layoutMetro(atlas, { ...base, connector: 'beta' }) // beta manual: ✕ at Authorize, Capture never reached
    expect(mark(b, 'manual', CAPTURE)?.muted).toBe(true)
    expect(mark(l, 'auto', AUTH)?.muted).toBe(false)
  })

  it("marks the signal station 'same' when rolled up same", () => {
    const l = layoutMetro(atlas, { ...base, connector: 'alpha' })
    expect(mark(l, 'threeds', AUTH)?.state).toBe('same')
    expect(mark(l, 'threeds', CAPTURE)?.state).toBe('works')
  })

  it('counts states per row with no connector', () => {
    const l = layoutMetro(atlas, base)
    expect(l.rows[0].counts).toEqual({ works: 1, same: 0, no: 1, unknown: 0 })
    expect(l.marks.every(m => m.state === undefined)).toBe(true)
  })

  it('adds a bump for side steps, inline unless its type is selected (R37)', () => {
    const l = layoutMetro(atlas, base)
    expect(l.bumps).toHaveLength(1)
    expect(l.bumps[0]).toMatchObject({ typeId: 'threeds', side: 'challenge_3ds', y: l.rows[2].y, rise: false })
    const sel = layoutMetro(atlas, { ...base, typeId: 'threeds' })
    expect(sel.bumps[0]).toMatchObject({ side: 'challenge_3ds', y: BAND_H / 2, rise: true })
    expect(layoutMetro(atlas, { ...base, typeId: 'manual' }).bumps[0].rise).toBe(false)
  })

  it('puts a bump just left of the mark the customer returns to (R37)', () => {
    // challenge_3ds returns to the step after the signal station: Capture
    for (const o of [base, { ...base, connector: 'alpha' }]) {
      const l = layoutMetro(atlas, o)
      const next = mark(l, 'threeds', CAPTURE)!
      const gap = next.x - l.bumps[0].x
      expect(gap).toBeGreaterThan(0)
      expect(gap).toBeLessThanOrEqual(COL_W / 2)
    }
    // wallet_sheet / external_3ds return to the signal station itself
    const wallet = { ...atlas, payment_types: [type('w', 'wallet', [AUTH], ['wallet_sheet'])] }
    const l = layoutMetro(wallet, base)
    const gap = mark(l, 'w', AUTH)!.x - l.bumps[0].x
    expect(gap).toBeGreaterThan(0)
    expect(gap).toBeLessThanOrEqual(COL_W / 2)
  })

  it('always shows sign-in stations even when no row stops there', () => {
    const l = layoutMetro(atlas, base)
    expect(l.columns.some(c => c.station === SIGN_IN)).toBe(true)
  })

  it("hides phase 'other' stations", () => {
    const l = layoutMetro(atlas, base)
    expect(l.columns.some(c => c.station === 'DisputeService.Defend')).toBe(false)
    expect(l.phases.some(p => p.id === 'other')).toBe(false)
  })

  it('branches only for the selected type', () => {
    expect(layoutMetro(atlas, base).branches).toHaveLength(0)
    const l = layoutMetro(atlas, { ...base, typeId: 'manual' })
    expect(l.branches.some(b => b.to === 'PaymentService.Refund' && b.from === CAPTURE)).toBe(true)
    expect(l.branches.every(b => b.typeId === 'manual')).toBe(true)
  })

  it('draws bars where two or more marks share a column', () => {
    const l = layoutMetro(atlas, base)
    const bar = l.bars.find(b => b.station === AUTH)
    expect(bar).toEqual({ station: AUTH, x: l.columns[2].x, y1: l.rows[0].y, y2: l.rows[2].y })
  })

  it('adds one row per discovered item when asked', () => {
    const l = layoutMetro(atlas, { ...base, showDiscovered: true })
    expect(l.rows).toHaveLength(4)
    expect(l.marks.filter(m => m.typeId === 'flag:x')).toHaveLength(1)
  })

  it('reads a header node per column: size with no connector, state with one', () => {
    const none = layoutMetro(atlas, base)
    expect(none.columns[2].r).toBe(10) // both connectors implement or stub Authorize: alpha implements, max is 1
    expect(none.columns[0].r).toBe(4)
    const a = layoutMetro(atlas, { ...base, connector: 'alpha' })
    expect(a.columns[2].state).toBe('works')
    expect(a.columns[3].state).toBe('no')
  })
})
