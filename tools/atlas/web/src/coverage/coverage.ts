import { pmState } from '../support'
import type { Atlas, Connector, PaymentType, PmFamily, SupportState } from '../types'

export type SortBy = 'works' | 'name'
export const STATES: SupportState[] = ['works', 'same', 'no', 'unknown']
const AUTHORIZE = 'PaymentService.Authorize'

/** The pm a type is judged with: the selected one when the type applies to it, else the type's first. */
export const typePm = (type: Pick<PaymentType, 'pms'>, pm: string) => (type.pms.includes(pm) ? pm : type.pms[0])

export interface CoverageMatrix {
  types: PaymentType[]
  connectors: Connector[] // payment connectors only, sorted
  authenticators: Connector[] // no payment-type roll-up: listed apart, never in the grid
  pmFor(typeId: string): string
  cell(typeId: string, connId: string): SupportState
  totals: Record<string, Record<SupportState, number>>
}

export function coverageMatrix(a: Pick<Atlas, 'payment_types' | 'connectors'>, pm: string, sortBy: SortBy): CoverageMatrix {
  const types = a.payment_types
  const pms = new Map(types.map(t => [t.id, typePm(t, pm)]))
  const byId = new Map(a.connectors.map(c => [c.id, c]))
  const pmFor = (typeId: string) => pms.get(typeId) ?? pm
  const cell = (typeId: string, connId: string): SupportState =>
    byId.get(connId)?.support[typeId]?.[pmFor(typeId)] ?? 'unknown'

  const payment = a.connectors.filter(c => !c.authenticator)
  const works = new Map(payment.map(c => [c.id, types.filter(t => cell(t.id, c.id) === 'works').length]))
  const byName = (x: Connector, y: Connector) => x.name.localeCompare(y.name)
  const connectors = [...payment].sort(sortBy === 'works' ? (x, y) => works.get(y.id)! - works.get(x.id)! || byName(x, y) : byName)

  const totals: CoverageMatrix['totals'] = {}
  for (const t of types) {
    totals[t.id] = { works: 0, same: 0, no: 0, unknown: 0 }
    for (const c of payment) totals[t.id][cell(t.id, c.id)]++
  }
  return { types, connectors, authenticators: a.connectors.filter(c => c.authenticator), pmFor, cell, totals }
}

/**
 * A connector's Authorize state for a pm family: works when the probe ran ≥1 of its pms, else unknown when any is
 * unjudged (a probe gap is never ✕), else no.
 */
export function familyState(c: Connector, family: PmFamily): SupportState {
  const cs = c.stations[AUTHORIZE]
  if (!cs) return 'unknown'
  const states = family.pms.map(p => pmState(cs, p.id))
  return states.includes('works') ? 'works' : states.includes('unknown') ? 'unknown' : 'no'
}

/** Per pm family: how many payment connectors' Authorize probe works for at least one pm in it. */
export function familyCoverage(a: Pick<Atlas, 'pm_families' | 'connectors'>) {
  const payment = a.connectors.filter(c => !c.authenticator)
  return a.pm_families.map(f => ({
    id: f.id,
    label: f.label,
    count: payment.filter(c => familyState(c, f) === 'works').length,
    of: payment.length,
  }))
}
