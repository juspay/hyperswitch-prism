import { describe, expect, it } from 'vitest'
import type { Atlas, Connector, ConnectorStation, PaymentType, PhaseId, Station } from '../types'
import { buildGraph, searchCommit } from './graph'

const SRC = { file: 'x.proto', line: 1 }
const station = (id: string, phase: PhaseId): Station => ({
  id, label: id.split('.')[1], phase, flow_key: id, marker: null, aliases: [], request: '', response: '', description: '',
  ev: 'declared', src: SRC, request_src: SRC, tests: { suite: null, scenarios: [] },
})
const type = (id: string, steps: PaymentType['steps']): PaymentType => ({
  id, name: id, family: 'recurring', steps, side_steps: [], pms: ['Card'], base: null, guest: false,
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

const atlas = {
  stations: [
    station('CustomerService.Create', 'setup'),
    station('PaymentService.Authorize', 'pay'),
    station('PaymentService.Capture', 'adjust'),
    station('DisputeService.Defend', 'other'),
  ],
  payment_types: [
    type('repeat-cit', [
      { station: 'CustomerService.Create', optional: true },
      { station: 'PaymentService.Authorize' },
      { station: 'PaymentService.Capture' },
    ]),
  ],
  discovered: [],
  pm_families: [
    { id: 'card', label: 'Card', pms: [{ id: 'Card', label: 'Card' }] },
    { id: 'wallet', label: 'Wallet', pms: [{ id: 'ApplePay', label: 'Apple Pay' }] },
    { id: 'upi', label: 'UPI', pms: [{ id: 'UpiCollect', label: 'UPI Collect' }] },
  ],
  connectors: [
    connector('stripe', {
      auth: { scheme: 'bearer', header: 'Authorization', template: null, ev: 'ran', evidence: '' },
      formats: ['form', 'json'],
      stations: {
        // ApplePay is a probe gap: not "works", so no wallet edge; UpiCollect is refused
        'PaymentService.Authorize': at('implemented', { Card: 'works', ApplePay: 'unknown', UpiCollect: 'no' }),
        'PaymentService.Capture': at('stub'),
        'DisputeService.Defend': at('unsupported'),
      },
    }),
    connector('paypal', { auth: { scheme: 'oauth', header: 'Authorization', template: null, ev: 'ran', evidence: '' }, formats: ['json'] }),
  ],
} as unknown as Atlas

const ids = (els: ReturnType<typeof buildGraph>) => els.map(e => e.data.id)
const edge = (els: ReturnType<typeof buildGraph>, s: string, t: string) =>
  els.find(e => e.data.source === s && e.data.target === t)

describe('buildGraph', () => {
  it('the default view has no connectors, but has stations and named types', () => {
    const els = buildGraph(atlas, { connectors: [] })
    expect(ids(els).some(id => id?.startsWith('cn:'))).toBe(false)
    expect(ids(els)).toContain('st:PaymentService.Authorize')
    expect(ids(els)).toContain('pt:repeat-cit')
  })

  it('includes phase "other" stations', () => {
    expect(ids(buildGraph(atlas, { connectors: [] }))).toContain('st:DisputeService.Defend')
  })

  it('links a type to its steps, optional steps dashed', () => {
    const els = buildGraph(atlas, { connectors: [] })
    expect(edge(els, 'pt:repeat-cit', 'st:PaymentService.Authorize')?.classes ?? '').not.toContain('optional')
    expect(edge(els, 'pt:repeat-cit', 'st:CustomerService.Create')?.classes).toContain('optional')
    expect(edge(els, 'st:PaymentService.Authorize', 'st:PaymentService.Capture')).toBeDefined()
  })

  it('an included connector links to its auth scheme, formats and pm families', () => {
    const els = buildGraph(atlas, { connectors: ['stripe'] })
    expect(edge(els, 'cn:stripe', 'auth:bearer')).toBeDefined()
    expect(edge(els, 'cn:stripe', 'fmt:form')).toBeDefined()
    expect(edge(els, 'cn:stripe', 'fmt:json')).toBeDefined()
    expect(edge(els, 'cn:stripe', 'pmf:card')).toBeDefined()
    expect(edge(els, 'cn:stripe', 'pmf:wallet')).toBeUndefined() // probe gap is unknown, not works
    expect(edge(els, 'cn:stripe', 'pmf:upi')).toBeUndefined()
    expect(ids(els)).not.toContain('cn:paypal')
  })

  it('links a connector to a station only where it is implemented', () => {
    const els = buildGraph(atlas, { connectors: ['stripe'] })
    expect(edge(els, 'cn:stripe', 'st:PaymentService.Authorize')).toBeDefined()
    expect(edge(els, 'cn:stripe', 'st:PaymentService.Capture')).toBeUndefined() // stub
    expect(edge(els, 'cn:stripe', 'st:DisputeService.Defend')).toBeUndefined() // unsupported
  })

  it('focus fades everything outside the focus node\'s closed neighbourhood', () => {
    const els = buildGraph(atlas, { connectors: ['stripe'], focus: 'cn:stripe' })
    const cls = (id: string) => els.find(e => e.data.id === id)?.classes ?? ''
    expect(cls('st:DisputeService.Defend')).toContain('faded')
    expect(cls('st:PaymentService.Authorize')).not.toContain('faded')
    expect(cls('cn:stripe')).not.toContain('faded')
    expect(cls('auth:bearer')).not.toContain('faded')
    expect(cls('pt:repeat-cit')).toContain('faded')
  })
})

describe('searchCommit', () => {
  const opts = ['Worldpay', 'WorldpayVantiv', 'Payme', 'PaymentService.Authorize', 'Paypal']
  it('typing a name that prefixes another picks nothing until Enter', () => {
    expect(searchCommit('Worldpay', opts, 'type')).toBeUndefined()
    expect(searchCommit('payme', opts, 'type')).toBeUndefined()
    expect(searchCommit('worldpay', opts, 'enter')).toBe('Worldpay')
  })
  it('a datalist selection picks at once, even a prefix of another name', () => {
    expect(searchCommit('Worldpay', opts, 'select')).toBe('Worldpay')
    expect(searchCommit('WorldpayVantiv', opts, 'select')).toBe('WorldpayVantiv')
  })
  it('typing a name nothing else starts with picks it', () => {
    expect(searchCommit('paypal', opts, 'type')).toBe('Paypal')
  })
  it('partial or unknown text never picks, even on Enter', () => {
    expect(searchCommit('World', opts, 'type')).toBeUndefined()
    expect(searchCommit('nope', opts, 'enter')).toBeUndefined()
  })
})
