import { stationState } from '../support'
import type { Atlas, PhaseId, SupportState } from '../types'

export const COL_W = 112
export const PHASE_GAP = 28
export const PAD = 180 // left gutter: row labels
export const PAD_RIGHT = 64
export const ROW_H = 34
export const FAMILY_GAP = 14
export const BAND_H = 72 // the customer's-device band above the server tracks
export const PAD_TOP = 24
export const PAD_BOTTOM = 40

const AUTHORIZE = 'PaymentService.Authorize'
const CAPTURE = 'PaymentService.Capture'
// After the last step, any line can take these (spec: refund / void / sync / webhook are branches).
const AFTER = ['PaymentService.Get', 'PaymentService.Refund', 'RefundService.Get', 'EventService.ParseEvent']
// Side steps that happen after the signal station (the customer comes back from a redirect); the rest come before.
const SIDE_AFTER = new Set(['redirect'])

export interface MetroOptions {
  connector?: string
  pm: string
  showDiscovered: boolean
  typeId?: string
}

export interface Column {
  station: string
  x: number
  phase: PhaseId
  r: number // header node radius: by how many connectors implement it, or fixed with a connector selected
  implemented: number // connectors implementing it
  state?: SupportState // with a connector: its state here for the pm
}

export interface Row {
  typeId: string
  y: number
  label: string
  discovered: boolean
  pm?: string // the pm this row was judged with (its first pm when it doesn't take the selected one)
  state?: SupportState // with a connector: the type's rolled-up state
  reason?: string
  counts?: Record<SupportState, number> // with no connector: connectors in each state
}

export interface Mark {
  typeId: string
  station: string
  x: number
  y: number
  state?: SupportState
  optional: boolean
}

export interface MetroLayout {
  width: number
  height: number
  phases: { id: PhaseId; label: string; x1: number; x2: number }[]
  columns: Column[]
  rows: Row[]
  marks: Mark[]
  bars: { station: string; x: number; y1: number; y2: number }[]
  bumps: { typeId: string; side: string; x: number; y: number }[]
  branches: { typeId: string; from: string; to: string; x1: number; x2: number; y: number }[]
}

/** Where every line, station and mark of the metro sits. Pure: Metro.tsx only draws it. */
export function layoutMetro(a: Atlas, o: MetroOptions): MetroLayout {
  const con = a.connectors.find(c => c.id === o.connector)
  const scored = con && !con.authenticator ? con : undefined // authenticators carry no payment-type roll-up

  // columns
  const phases = a.phases.filter(p => p.id !== 'other')
  const drawn = a.stations.filter(s => s.phase !== 'other')
  const implemented = (sid: string) => a.connectors.filter(c => c.stations[sid]?.status === 'implemented').length
  const max = Math.max(1, ...drawn.map(s => implemented(s.id)))
  const columns: Column[] = drawn.map((s, i) => {
    const n = implemented(s.id)
    const x = PAD + i * COL_W + phases.findIndex(p => p.id === s.phase) * PHASE_GAP
    return con
      ? { station: s.id, x, phase: s.phase, r: 6, implemented: n, state: stationState(con.stations[s.id], o.pm) }
      : { station: s.id, x, phase: s.phase, r: 4 + 6 * Math.sqrt(n / max), implemented: n }
  })
  const xOf = new Map(columns.map(c => [c.station, c.x]))
  const phaseSpans = phases.flatMap(p => {
    const xs = columns.filter(c => c.phase === p.id).map(c => c.x)
    return xs.length ? [{ id: p.id, label: p.label, x1: xs[0] - COL_W / 2, x2: xs[xs.length - 1] + COL_W / 2 }] : []
  })

  // rows
  const rows: Row[] = []
  const marks: Mark[] = []
  const bumps: MetroLayout['bumps'] = []
  const branches: MetroLayout['branches'] = []
  let y = BAND_H + PAD_TOP
  let family: string | undefined
  const nextY = (fam: string) => {
    if (family !== undefined && fam !== family) y += FAMILY_GAP
    family = fam
    const at = y
    y += ROW_H
    return at
  }

  for (const t of a.payment_types) {
    const rowY = nextY(t.family)
    const pm = t.pms.includes(o.pm) ? o.pm : t.pms[0]
    const row: Row = { typeId: t.id, y: rowY, label: t.name, discovered: false, pm }
    const conSteps = scored?.type_steps[t.id]
    const steps = conSteps
      ? conSteps.map(station => ({ station, optional: false }))
      : t.steps.map(s => ({ station: s.station, optional: !!s.optional }))

    let states: (SupportState | undefined)[] = steps.map(() => undefined)
    const state = scored?.support[t.id]?.[pm]
    if (scored && state) {
      const reason = scored.reasons[t.id]?.[pm]
      row.state = state
      row.reason = reason?.text
      const at = reason?.station ? steps.findIndex(s => s.station === reason.station) : -1
      states = steps.map((_, i) => {
        if (state === 'works') return 'works'
        if (state === 'same') return i === at ? 'same' : 'works'
        // no / unknown: the station it stops at; after it nothing ran. Before a "no" a step may still be unconfirmed,
        // so only an "unknown" (the first unconfirmed step) vouches for the steps before it.
        if (i === at) return state
        return i < at && state === 'unknown' ? 'works' : undefined
      })
    } else if (!con) {
      const counts: Record<SupportState, number> = { works: 0, same: 0, no: 0, unknown: 0 }
      for (const c of a.connectors) {
        const s = c.support[t.id]?.[pm]
        if (s) counts[s]++
      }
      row.counts = counts
    }
    rows.push(row)

    const own = steps.flatMap((s, i) => {
      const x = xOf.get(s.station)
      return x === undefined ? [] : [{ typeId: t.id, station: s.station, x, y: rowY, state: states[i], optional: s.optional }]
    })
    marks.push(...own)

    // side steps rise into the device band, around the signal station
    const anchor = Math.max(0, own.findIndex(m => m.station === t.signal.station)) // ponytail: two side steps in one gap overlap
    for (const side of t.side_steps) {
      const m = own[anchor]
      if (!m) break
      const other = SIDE_AFTER.has(side) ? (own[anchor + 1]?.x ?? m.x + COL_W) : (own[anchor - 1]?.x ?? m.x - COL_W)
      bumps.push({ typeId: t.id, side, x: (m.x + other) / 2, y: BAND_H / 2 })
    }

    if (t.id === o.typeId) {
      const ids = steps.map(s => s.station)
      const pairs: [string, string][] = AFTER.map(to => [ids[ids.length - 1], to])
      if (ids.includes(CAPTURE)) pairs.push([AUTHORIZE, 'PaymentService.Void'], [CAPTURE, 'PaymentService.Reverse'])
      pairs.push(['EventService.ParseEvent', 'EventService.HandleEvent'])
      for (const [from, to] of pairs) {
        const x1 = xOf.get(from)
        const x2 = xOf.get(to)
        if (x1 !== undefined && x2 !== undefined) branches.push({ typeId: t.id, from, to, x1, x2, y: rowY })
      }
    }
  }

  if (o.showDiscovered) {
    for (const d of a.discovered) {
      const rowY = nextY('discovered')
      rows.push({ typeId: d.id, y: rowY, label: d.label, discovered: true })
      const x = xOf.get(d.station)
      if (x !== undefined) marks.push({ typeId: d.id, station: d.station, x, y: rowY, optional: false })
    }
  }

  const bars = columns.flatMap(c => {
    const ys = marks.filter(m => m.station === c.station).map(m => m.y)
    return ys.length >= 2 ? [{ station: c.station, x: c.x, y1: Math.min(...ys), y2: Math.max(...ys) }] : []
  })

  return {
    width: (columns.at(-1)?.x ?? PAD) + COL_W / 2 + PAD_RIGHT,
    height: y + PAD_BOTTOM,
    phases: phaseSpans,
    columns,
    rows,
    marks,
    bars,
    bumps,
    branches,
  }
}
