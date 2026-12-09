import { useMemo, useState, type KeyboardEvent } from 'react'
import { focusInspector } from '../inspector/Inspector'
import { useSelection } from '../state'
import { dashFor, typeColor } from '../theme'
import type { Atlas, SupportState } from '../types'
import { STATE_LABEL, StateGlyph } from '../ui/StateGlyph'
import { BAND_H, COL_W, PAD, PAD_BOTTOM, ROW_H, layoutMetro, type Mark, type MetroLayout, type Row } from './layout'

const HEAD_H = 112 // phase labels + station labels + header nodes, above the device band
const NODE_Y = -16
const GUTTER = PAD - 12 // the sticky label column
const SHIFT = COL_W / 2 - 12 // moves the map right so the first column's label clears the gutter
const STATES: SupportState[] = ['works', 'same', 'no', 'unknown']
const DISCOVERED_DASH = dashFor({ family: 'discovered' })

type Pt = { x: number; y: number }

/** A polyline as a path with rounded corners: the transit-map bend. */
function rounded(pts: Pt[], r = 8): string {
  let d = `M${pts[0].x},${pts[0].y}`
  for (let i = 1; i < pts.length - 1; i++) {
    const [a, p, b] = [pts[i - 1], pts[i], pts[i + 1]]
    const d1 = Math.hypot(p.x - a.x, p.y - a.y) || 1
    const d2 = Math.hypot(b.x - p.x, b.y - p.y) || 1
    const k1 = Math.min(r, d1 / 2) / d1
    const k2 = Math.min(r, d2 / 2) / d2
    d += `L${p.x - (p.x - a.x) * k1},${p.y - (p.y - a.y) * k1}Q${p.x},${p.y} ${p.x + (b.x - p.x) * k2},${p.y + (b.y - p.y) * k2}`
  }
  const z = pts[pts.length - 1]
  return `${d}L${z.x},${z.y}`
}

/** Station labels wrap at camel-case and dot boundaries, at most ~15 characters a line. */
function wrap(label: string, max = 15): string[] {
  const parts = label.replace(/([a-z])([A-Z])/g, '$1​$2').replace(/\./g, '.​').split('​')
  const lines: string[] = []
  for (const p of parts) {
    if (lines.length && (lines[lines.length - 1] + p).length <= max) lines[lines.length - 1] += p
    else lines.push(p)
  }
  return lines
}

type Bump = MetroLayout['bumps'][number]

/** Band labels for the rises of the selected type; rises closer than 120px share one label. */
function riseLabels(l: MetroLayout) {
  const out: Bump[][] = []
  for (const b of l.bumps.filter(b => b.rise).sort((p, q) => p.x - q.x)) {
    const last = out[out.length - 1]
    if (last && b.x - last[last.length - 1].x <= 120) last.push(b)
    else out.push([b])
  }
  return out.map(c => ({ x: c.reduce((t, b) => t + b.x, 0) / c.length, sides: [...new Set(c.map(b => b.side))] }))
}

const onEnter = (go: () => void) => (e: KeyboardEvent) => {
  if (e.key === 'Enter' || e.key === ' ') {
    e.preventDefault()
    go()
  }
}

export function Metro({ atlas }: { atlas: Atlas }) {
  const { connector, pm, typeId, station, set } = useSelection()
  const [showDiscovered, setShowDiscovered] = useState(false)
  const [hover, setHover] = useState<string>()
  const l = useMemo(
    () => layoutMetro(atlas, { connector, pm, showDiscovered, typeId }),
    [atlas, connector, pm, showDiscovered, typeId],
  )
  const con = atlas.connectors.find(c => c.id === connector)
  const stationLabel = useMemo(() => new Map(atlas.stations.map(s => [s.id, s.label])), [atlas])
  const pmLabel = useMemo(
    () => new Map(atlas.pm_families.flatMap(f => f.pms.map(p => [p.id, p.label] as const))),
    [atlas],
  )
  const groups = useMemo(() => riseLabels(l), [l])
  const sideLabel = new Map(atlas.side_steps.map(s => [s.id, s.label]))
  const active = hover ?? typeId
  const dim = (id: string) => (active && active !== id ? 0.18 : 1)
  const selectedRow = l.rows.find(r => r.typeId === typeId)
  const pickRow = (id: string) => set({ typeId: typeId === id ? undefined : id })
  const bottom = l.height - PAD_BOTTOM + 8
  // Re-activating the open station changes no state, so focus is moved into the drawer here too.
  const openMark = (m: Mark) => {
    set({ typeId: m.typeId, station: m.station })
    focusInspector()
  }

  return (
    <section aria-label="Metro map" className="flex flex-col">
      <div className="flex flex-wrap items-start gap-x-8 gap-y-3 px-5 pt-4 pb-3">
        <p className="max-w-[60ch] text-sm text-ink-2">
          Each line is a payment type, running left to right through the prism calls it makes. Lines that rise into
          the shaded band hand over to the customer's device.
          {!con && ' Pick a connector to see where its lines stop.'}
        </p>
        <ul aria-label="Key" className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[13px] text-ink-2">
          {STATES.map(s => <li key={s} className="flex items-center gap-1.5"><StateGlyph state={s} size={13} />{STATE_LABEL[s]}</li>)}
        </ul>
        <label className="ml-auto flex items-center gap-2 text-[13px] text-ink-2">
          <input type="checkbox" checked={showDiscovered} onChange={e => setShowDiscovered(e.target.checked)}
            className="size-4 accent-[var(--ink)]" />
          Show {atlas.discovered.length} signals found in code
        </label>
      </div>
      {con?.authenticator && (
        <p role="note" className="mx-5 mb-3 max-w-[80ch] rounded-[4px] bg-warn-bg px-3 py-2 text-sm text-warn-ink">
          {con.name} is an authenticator. Authenticators are not part of payment-type coverage, so its lines carry no
          marks. The filled stations in the header are the calls it implements.
        </p>
      )}
      {selectedRow && (
        <p className="mx-5 mb-3 flex flex-wrap items-baseline gap-x-3 text-sm text-ink-2">
          <span><strong className="font-semibold text-ink">{selectedRow.label}</strong>: dashed branches show where
            it can go next: sync, refund, void and webhooks.</span>
          <button type="button" onClick={() => set({ typeId: undefined, station: undefined })}
            className="text-ink underline underline-offset-2 hover:no-underline">Clear</button>
        </p>
      )}

      <div className="overflow-x-auto border-t border-rule">
        <div className="relative" style={{ width: l.width + SHIFT, height: l.height + HEAD_H }}>
          <svg className="pointer-events-none absolute inset-0 select-none" width={l.width + SHIFT} height={l.height + HEAD_H}
            viewBox={`${-SHIFT} ${-HEAD_H} ${l.width + SHIFT} ${l.height + HEAD_H}`} role="group" aria-label="Payment type lines">
            {/* customer's device band */}
            <rect x={-SHIFT} y={0} width={l.width + SHIFT} height={BAND_H} style={{ fill: 'var(--sunk)' }} />
            <line x1={-SHIFT} x2={l.width} y1={BAND_H} y2={BAND_H} strokeWidth={1} style={{ stroke: 'var(--rule)' }} />

            {/* phases */}
            {l.phases.map((p, i) => (
              <g key={p.id}>
                {i > 0 && <line x1={p.x1 - 14} x2={p.x1 - 14} y1={-HEAD_H + 8} y2={bottom} strokeWidth={1}
                  style={{ stroke: 'var(--rule)' }} />}
                <text x={p.x1 + 8} y={-HEAD_H + 22} className="font-condensed text-[13px] font-semibold"
                  style={{ fill: 'var(--ink)' }}>{p.label}</text>
              </g>
            ))}

            {/* columns: guide, label, header node */}
            {l.columns.map(c => {
              const lines = wrap(stationLabel.get(c.station) ?? c.station)
              const title = c.state
                ? `${stationLabel.get(c.station)}: ${con?.name} ${c.state === 'works' ? 'implements it' : STATE_LABEL[c.state]}`
                : `${stationLabel.get(c.station)}: ${c.implemented} of ${atlas.connectors.length} connectors implement it`
              return (
                <g key={c.station} className="pointer-events-auto">
                  <title>{title}</title>
                  <line x1={c.x} x2={c.x} y1={NODE_Y} y2={bottom} strokeWidth={1} strokeDasharray="2 4" pointerEvents="none"
                    style={{ stroke: 'var(--control)' }} opacity={0.5} />
                  <text x={c.x} textAnchor="middle" className="font-condensed text-[11.5px]" style={{ fill: 'var(--ink-2)' }}>
                    {lines.map((t, i) => <tspan key={i} x={c.x} y={NODE_Y - 18 - (lines.length - 1 - i) * 13}>{t}</tspan>)}
                  </text>
                  {c.state === undefined || c.state === 'works'
                    ? <circle cx={c.x} cy={NODE_Y} r={c.r} style={{ fill: 'var(--ink-2)' }} />
                    : <circle cx={c.x} cy={NODE_Y} r={c.r - 0.75} strokeWidth={1.5}
                      strokeDasharray={c.state === 'unknown' ? '2 2' : undefined}
                      style={{ fill: 'var(--surface)', stroke: 'var(--control)' }} />}
                </g>
              )
            })}

            {/* side steps in the band */}
            {groups.map(g => (
              <text key={g.x} x={g.x} y={16} textAnchor="middle" className="font-condensed text-[12px] font-medium"
                style={{ fill: 'var(--ink-2)' }}>{g.sides.map(s => sideLabel.get(s) ?? s).join(' / ')}</text>
            ))}

            {/* interchange bars, under the lines */}
            {l.bars.map(b => (
              <rect key={b.station} x={b.x - 7} y={b.y1 - 7} width={14} height={b.y2 - b.y1 + 14} rx={7} strokeWidth={1.25}
                style={{ fill: 'var(--surface)', stroke: 'var(--control)' }} />
            ))}

            {l.rows.map(row => (
              <RowLine key={row.typeId} layer="line" row={row} atlas={atlas} l={l} sideLabel={sideLabel} opacity={dim(row.typeId)}
                onHover={setHover} stationLabel={stationLabel} open={openMark} />
            ))}

            {/* origin labels sit above every line, so a rising line never hides a count */}
            {l.rows.map(row => {
              const first = l.marks.find(m => m.typeId === row.typeId)
              if (!first) return null
              const single = l.marks.filter(m => m.typeId === row.typeId).length === 1
              const note = row.pm && row.pm !== pm ? `as ${pmLabel.get(row.pm) ?? row.pm}` : undefined
              return (
                <g key={row.typeId} opacity={dim(row.typeId)}>
                  <Origin x={first.x - (single ? COL_W * 0.3 + 10 : 18)} y={row.y} counts={row.counts} note={note} />
                </g>
              )
            })}

            {/* branches of the selected type */}
            {l.branches.map(b => {
              const color = typeColor(atlas, b.typeId)
              const h = 14 + Math.min(34, (b.x2 - b.x1) * 0.05)
              const k = (b.x2 - b.x1) * 0.3
              return (
                <path key={`${b.from}>${b.to}`} d={`M${b.x1},${b.y}C${b.x1 + k},${b.y - h} ${b.x2 - k},${b.y - h} ${b.x2},${b.y}`}
                  fill="none" strokeWidth={2.5} strokeDasharray="6 5" strokeLinecap="round" style={{ stroke: color }} />
              )
            })}
            {/* marks last: nothing drawn above can take their clicks (R38) */}
            {l.rows.map(row => (
              <RowLine key={row.typeId} layer="marks" row={row} atlas={atlas} l={l} sideLabel={sideLabel} opacity={dim(row.typeId)}
                onHover={setHover} stationLabel={stationLabel}
                selected={typeId === row.typeId ? station : undefined} open={openMark} />
            ))}
            {[...new Set(l.branches.map(b => b.to))].map(to => {
              const b = l.branches.find(x => x.to === to)!
              const m: Mark = { typeId: b.typeId, station: to, x: b.x2, y: b.y, optional: false }
              return <MarkGlyph key={to} m={m} color={typeColor(atlas, b.typeId)} selected={station === to}
                label={`${selectedRow?.label} can branch to ${stationLabel.get(to)}`}
                open={() => openMark(m)} />
            })}
          </svg>

          {/* gutter: row labels stay put while the map scrolls */}
          <div className="sticky left-0 z-10 border-r border-rule bg-surface" style={{ width: GUTTER, height: l.height + HEAD_H }}>
            <p className="absolute left-4 font-condensed text-[13px] font-semibold text-ink" style={{ top: HEAD_H - 40 }}>
              Payment types
            </p>
            <div className="absolute inset-x-0 flex items-center bg-sunk px-4 font-condensed text-[13px] font-medium text-ink-2"
              style={{ top: HEAD_H, height: BAND_H }}>
              Customer's device
            </div>
            {l.rows.map(row => {
              const color = typeColor(atlas, row.typeId)
              return (
                <button key={row.typeId} type="button" aria-pressed={typeId === row.typeId}
                  title={row.reason ? `${row.label}: ${row.reason}` : row.label}
                  onClick={() => pickRow(row.typeId)} onMouseEnter={() => setHover(row.typeId)}
                  onMouseLeave={() => setHover(undefined)}
                  className="absolute inset-x-0 flex items-center gap-1.5 pr-1 pl-2 text-left font-condensed text-[12px] leading-[13px] text-ink hover:bg-sunk aria-pressed:bg-sunk aria-pressed:font-semibold"
                  style={{ top: HEAD_H + row.y - ROW_H / 2, height: ROW_H, opacity: dim(row.typeId) }}>
                  <svg width="12" height="8" aria-hidden="true" className="shrink-0">
                    <line x1="2" y1="4" x2="10" y2="4" strokeWidth="4" strokeLinecap="round" style={{ stroke: color }}
                      strokeDasharray={row.discovered ? '4 3' : undefined} />
                  </svg>
                  {row.state && <StateGlyph state={row.state} size={13} />}
                  <span className="line-clamp-2 break-words">{row.label}</span>
                </button>
              )
            })}
          </div>
        </div>
      </div>
    </section>
  )
}

/** One payment type's line (layer "line") or its clickable marks (layer "marks", drawn above everything). */
function RowLine({ layer, row, atlas, l, sideLabel, opacity, onHover, stationLabel, selected, open }: {
  layer: 'line' | 'marks'
  row: Row
  atlas: Atlas
  l: MetroLayout
  sideLabel: Map<string, string>
  opacity: number
  onHover: (id: string | undefined) => void
  stationLabel: Map<string, string>
  selected?: string
  open: (m: Mark) => void
}) {
  const color = typeColor(atlas, row.typeId)
  const marks = l.marks.filter(m => m.typeId === row.typeId)
  if (!marks.length) return null
  const pts: Pt[] = marks.map(m => ({ x: m.x, y: m.y }))
  const bumps = l.bumps.filter(b => b.typeId === row.typeId)
  for (const b of bumps.filter(b => b.rise)) {
    pts.push({ x: b.x - 9, y: row.y }, { x: b.x - 9, y: b.y }, { x: b.x + 9, y: b.y }, { x: b.x + 9, y: row.y })
  }
  pts.sort((p, q) => p.x - q.x) // stable: a bump's up and down legs keep their order
  const first = marks[0].x
  const last = marks[marks.length - 1].x
  const d = pts.length > 1 ? rounded(pts) : `M${first - COL_W * 0.3},${row.y}H${first + COL_W * 0.3}`

  const hover = { onMouseEnter: () => onHover(row.typeId), onMouseLeave: () => onHover(undefined) }
  if (layer === 'marks') {
    return (
      <g opacity={opacity} {...hover} style={{ transition: 'opacity 120ms' }}>
        {marks.map(m => (
          <MarkGlyph key={m.station} m={m} color={color} muted={!!row.state && !m.state} selected={selected === m.station} open={() => open(m)}
            label={`${row.label} at ${stationLabel.get(m.station) ?? m.station}: ${
              m.state ? STATE_LABEL[m.state] : m.optional ? 'optional step' : 'stop'}${
              m.state && m.state !== 'works' && row.reason ? `. ${row.reason}` : ''}`} />
        ))}
      </g>
    )
  }
  return (
    <g opacity={opacity} {...hover} style={{ transition: 'opacity 120ms' }}>
      <rect x={Math.min(first, last) - 24} y={row.y - ROW_H / 2} width={Math.abs(last - first) + 48} height={ROW_H}
        fill="transparent" className="pointer-events-auto" />
      <path d={d} fill="none" strokeWidth={5} strokeLinecap="round" strokeLinejoin="round"
        strokeDasharray={row.discovered ? DISCOVERED_DASH : undefined} style={{ stroke: color }} />
      {bumps.filter(b => !b.rise).map(b => (
        <DeviceChip key={b.side} x={b.x} y={b.y} color={color} label={sideLabel.get(b.side) ?? b.side} />
      ))}
    </g>
  )
}

/** A side step on an unselected row: a small device pill on the line, named on hover and focus (R37). */
function DeviceChip({ x, y, color, label }: { x: number; y: number; color: string; label: string }) {
  const w = label.length * 6 + 12
  const about = `${label}: hands over to the customer's device`
  return (
    <g tabIndex={0} role="img" aria-label={about} transform={`translate(${x},${y})`} className="group pointer-events-auto outline-none">
      <title>{about}</title>
      <rect x={-10} y={-7} width={20} height={14} rx={7} strokeWidth={1.5}
        className="group-focus-visible:stroke-ink" style={{ fill: 'var(--sunk)', stroke: color }} />
      {/* a phone: the customer's device */}
      <rect x={-3} y={-4.5} width={6} height={9} rx={1.5} fill="none" strokeWidth={1.25} style={{ stroke: 'var(--ink-2)' }} />
      <g className="pointer-events-none opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100">
        <rect x={-w / 2} y={-30} width={w} height={18} rx={4} style={{ fill: 'var(--ink)' }} />
        <text y={-17} textAnchor="middle" className="font-condensed text-[12px]" style={{ fill: 'var(--surface)' }}>{label}</text>
      </g>
    </g>
  )
}

/** Left of a line's first stop: the counts across connectors (no connector selected) and the pm it was judged with. */
function Origin({ x, y, counts, note }: { x: number; y: number; counts?: Record<SupportState, number>; note?: string }) {
  if (!counts && !note) return null
  const items = counts ? STATES.map(s => ({ s, n: counts[s], w: 16 + String(counts[s]).length * 6.6 + 8 })) : []
  const noteW = note ? note.length * 5.9 + 10 : 0
  const start = x - items.reduce((t, i) => t + i.w, 0) - noteW
  let cx = start + noteW
  return (
    <g className="font-condensed text-[12px]" aria-label={counts
      ? `Connectors: ${STATES.map(s => `${counts[s]} ${STATE_LABEL[s]}`).join(', ')}${note ? `, judged ${note}` : ''}`
      : `judged ${note}`}>
      <rect x={start - 6} y={y - 10} width={x - start + 6} height={20} rx={4} style={{ fill: 'var(--surface)' }} />
      {note && <text x={start} y={y + 4} style={{ fill: 'var(--muted)' }}>{note}</text>}
      {items.map(({ s, n, w }) => {
        const at = cx
        cx += w
        return (
          <g key={s} transform={`translate(${at},${y - 6})`}>
            <StateGlyph state={s} size={12} />
            <text x={16} y={10} style={{ fill: 'var(--ink-2)' }}>{n}</text>
          </g>
        )
      })}
    </g>
  )
}

function MarkGlyph({ m, color, label, selected, muted, open }: {
  m: Mark
  color: string
  label: string
  selected: boolean
  muted?: boolean // a step after where the connector stops: nothing ran there
  open: () => void
}) {
  return (
    <g tabIndex={0} role="button" aria-label={label} aria-pressed={selected} onClick={open} onKeyDown={onEnter(open)}
      transform={`translate(${m.x},${m.y})`} className="group pointer-events-auto cursor-pointer outline-none">
      <title>{label}</title>
      <circle r={14} fill="transparent" />
      <circle r={13} fill="none" strokeWidth={2}
        className={selected ? 'stroke-ink' : 'stroke-transparent group-hover:stroke-control group-focus-visible:stroke-ink'} />
      {m.state ? (
        <>
          <circle r={9} strokeWidth={2.5} style={{ fill: 'var(--surface)', stroke: color }} />
          <g transform="translate(-6,-6)"><StateGlyph state={m.state} size={12} /></g>
        </>
      ) : (
        <circle r={muted ? 4.5 : 5.5} strokeWidth={muted ? 2 : 3} strokeDasharray={m.optional ? '2.5 2' : undefined}
          style={{ fill: 'var(--surface)', stroke: muted ? 'var(--control)' : color }} />
      )}
    </g>
  )
}
