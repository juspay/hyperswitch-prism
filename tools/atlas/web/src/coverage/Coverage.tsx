import { useMemo, useState, type KeyboardEvent } from 'react'
import { useSelection } from '../state'
import { typeColor } from '../theme'
import type { Atlas, Connector } from '../types'
import { STATE_LABEL, StateGlyph } from '../ui/StateGlyph'
import { STATES, coverageMatrix, familyCoverage, type SortBy } from './coverage'

const CELL = 22 // px per connector column
const HEAD = 128 // rotated-name header height
const LABEL_W = 236 // sticky type column

export function Coverage({ atlas }: { atlas: Atlas }) {
  const { pm, connector, set } = useSelection()
  const [sortBy, setSortBy] = useState<SortBy>('works')
  const [at, setAt] = useState<[number, number]>([0, 0]) // roving focus: [row, col]
  const m = useMemo(() => coverageMatrix(atlas, pm, sortBy), [atlas, pm, sortBy])
  const families = useMemo(() => familyCoverage(atlas), [atlas])
  const pmLabel = useMemo(() => new Map(atlas.pm_families.flatMap(f => f.pms.map(p => [p.id, p.label] as const))), [atlas])
  const stationLabel = useMemo(() => new Map(atlas.stations.map(s => [s.id, s.label])), [atlas])
  const label = (id: string) => pmLabel.get(id) ?? id

  const open = (patch: { connector: string; typeId?: string }) =>
    set({ ...patch, typeId: patch.typeId, station: undefined, view: 'metro' })

  const move = (e: KeyboardEvent, r: number, c: number) => {
    const rows = m.types.length
    const cols = m.connectors.length
    const to = ({
      ArrowRight: [r, c + 1], ArrowLeft: [r, c - 1], ArrowDown: [r + 1, c], ArrowUp: [r - 1, c],
      Home: [r, 0], End: [r, cols - 1],
    } as Record<string, [number, number]>)[e.key]
    if (!to) return
    e.preventDefault()
    const next: [number, number] = [Math.max(0, Math.min(rows - 1, to[0])), Math.max(0, Math.min(cols - 1, to[1]))]
    setAt(next)
    document.getElementById(`cov-${next[0]}-${next[1]}`)?.focus()
  }

  return (
    <section aria-label="Coverage" className="flex flex-col gap-5 px-5 pt-4 pb-8">
      <div className="flex flex-wrap items-end gap-x-8 gap-y-3">
        <div className="max-w-[62ch]">
          <h2 className="text-lg font-semibold">What prism supports</h2>
          <p className="mt-0.5 text-sm text-ink-2">
            Every payment type against every payment connector, judged with <strong className="font-semibold text-ink">{label(pm)}</strong>.
            Hover a mark for the reason; click it to follow that connector's line on the metro.
          </p>
        </div>
        <ul aria-label="Key" className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[13px] text-ink-2">
          {STATES.map(s => <li key={s} className="flex items-center gap-1.5"><StateGlyph state={s} size={13} />{STATE_LABEL[s]}</li>)}
        </ul>
        <div role="group" aria-label="Sort connectors" className="ml-auto flex items-center gap-2 text-[13px] text-ink-2">
          <span>Sort connectors</span>
          <div className="flex overflow-hidden rounded-[4px] border border-control">
            {(['works', 'name'] as const).map(s => (
              <button key={s} type="button" aria-pressed={sortBy === s} onClick={() => setSortBy(s)}
                className="px-2.5 py-1 text-ink-2 hover:text-ink aria-pressed:bg-ink aria-pressed:text-surface">
                {s === 'works' ? 'Most working' : 'A to Z'}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="overflow-auto rounded-[4px] border border-rule" style={{ maxHeight: 'calc(100dvh - 15rem)' }}>
        <table role="grid" aria-label={`Payment types by connector, judged with ${label(pm)}`}
          className="border-separate border-spacing-0 font-condensed text-[13px]">
          <thead>
            <tr style={{ height: HEAD }}>
              <th scope="col" className="sticky top-0 left-0 z-[1000] border-r border-b border-rule bg-surface px-3 pb-2 text-left align-bottom font-semibold text-ink"
                style={{ width: LABEL_W, minWidth: LABEL_W }}>
                Payment type
                <span className="block text-[12px] font-normal text-muted">connectors: works, same as base</span>
              </th>
              {/* a rotated name leans over the columns to its right, so each head stacks above the next */}
              {m.connectors.map((c, i) => <ConnectorHead key={c.id} c={c} z={20 + m.connectors.length - i}
                selected={c.id === connector} onOpen={() => open({ connector: c.id })} />)}
              <th aria-hidden="true" className="sticky top-0 z-20 border-b border-rule bg-surface" style={{ minWidth: HEAD * 0.75 }} />
            </tr>
          </thead>
          <tbody>
            {m.types.map((t, r) => {
              const tot = m.totals[t.id]
              const typePm = m.pmFor(t.id)
              return (
                <tr key={t.id} className="group/row">
                  <th scope="row" className="sticky left-0 z-10 border-r border-b border-rule bg-surface px-3 py-0 text-left leading-[22px] font-normal group-hover/row:bg-sunk"
                    title={`${t.name}: ${STATES.map(s => `${tot[s]} ${STATE_LABEL[s]}`).join(', ')}`}>
                    <span className="flex items-center gap-2">
                      <svg width="14" height="8" aria-hidden="true" className="shrink-0">
                        <line x1="2" y1="4" x2="12" y2="4" strokeWidth="4" strokeLinecap="round" style={{ stroke: typeColor(atlas, t.id) }} />
                      </svg>
                      <span className="min-w-0 flex-1 truncate text-ink">
                        {t.name}
                        {typePm !== pm && <span className="ml-1.5 text-[12px] text-muted">as {label(typePm)}</span>}
                      </span>
                      <span className="flex shrink-0 items-center gap-1 tabular-nums text-ink-2">
                        <StateGlyph state="works" size={11} /><span className="w-6">{tot.works}</span>
                        <StateGlyph state="same" size={11} /><span className="w-5">{tot.same}</span>
                      </span>
                    </span>
                  </th>
                  {m.connectors.map((c, ci) => {
                    const state = m.cell(t.id, c.id)
                    const reason = c.reasons[t.id]?.[typePm]
                    const where = reason?.station ? ` (at ${stationLabel.get(reason.station) ?? reason.station})` : ''
                    const title = `${c.name}, ${t.name}${typePm !== pm ? ` as ${label(typePm)}` : ''}: ${STATE_LABEL[state]}${
                      reason?.text ? `. ${reason.text}${where}` : ''}`
                    const focused = at[0] === r && at[1] === ci
                    return (
                      <td key={c.id} className={`border-b border-rule p-0 text-center ${c.id === connector ? 'bg-sunk' : ''}`}>
                        <button id={`cov-${r}-${ci}`} type="button" tabIndex={focused ? 0 : -1} title={title} aria-label={title}
                          onClick={() => open({ connector: c.id, typeId: t.id })} onFocus={() => setAt([r, ci])} onKeyDown={e => move(e, r, ci)}
                          className="grid size-[22px] cursor-pointer place-items-center rounded-[3px] hover:bg-rule focus-visible:outline-offset-[-2px]"
                          style={{ width: CELL }}>
                          <StateGlyph state={state} size={12} />
                        </button>
                      </td>
                    )
                  })}
                  <td aria-hidden="true" className="border-b border-rule" />
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>

      <FamilyStrip families={families} />

      {m.authenticators.length > 0 && (
        <div>
          <h3 className="font-condensed text-[13px] font-semibold text-ink">Authenticators (not payment connectors)</h3>
          <p className="mt-0.5 max-w-[70ch] text-sm text-ink-2">
            They run a step such as 3DS or bank-account linking for a payment connector, so they have no payment types of their own.
          </p>
          <ul className="mt-2 flex flex-wrap gap-2">
            {m.authenticators.map(c => (
              <li key={c.id}>
                <button type="button" onClick={() => open({ connector: c.id })}
                  className="rounded-[4px] border border-control px-2 py-0.5 text-sm text-ink hover:bg-sunk">{c.name}</button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  )
}

/** A rotated connector name; clicking it opens the whole connector on the metro. */
function ConnectorHead({ c, z, selected, onOpen }: { c: Connector; z: number; selected: boolean; onOpen: () => void }) {
  return (
    <th scope="col" className={`sticky top-0 border-b border-rule p-0 align-bottom ${selected ? 'bg-sunk' : 'bg-surface'}`}
      style={{ width: CELL, minWidth: CELL, height: HEAD, zIndex: z }}>
      <div className="relative" style={{ width: CELL, height: HEAD }}>
        <button type="button" onClick={onOpen} title={`${c.name}: ${c.summary.works} of ${STATES.reduce((n, s) => n + c.summary[s], 0)} types work. Open on the metro`}
          className={`absolute bottom-1.5 left-[11px] origin-bottom-left -rotate-45 whitespace-nowrap rounded-[3px] px-1 text-left text-[12.5px] leading-[16px] hover:bg-rule hover:text-ink ${
            selected ? 'font-semibold text-ink' : 'text-ink-2'}`}>
          {c.name}
        </button>
      </div>
    </th>
  )
}

/** Authorize per payment-method family: how many connectors work for at least one method in it. */
function FamilyStrip({ families }: { families: ReturnType<typeof familyCoverage> }) {
  const of = families[0]?.of ?? 0
  return (
    <div>
      <h3 className="font-condensed text-[13px] font-semibold text-ink">Payment methods at Authorize</h3>
      <p className="mt-0.5 max-w-[70ch] text-sm text-ink-2">
        How many of the {of} payment connectors ran Authorize successfully for at least one method in each family.
      </p>
      <ul className="mt-2 grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-x-8 gap-y-1.5">
        {families.map(f => (
          <li key={f.id} className="grid grid-cols-[8.5rem_1fr_2.5rem] items-center gap-2 text-sm"
            title={`${f.label}: ${f.count} of ${f.of} connectors`}>
            <span className="truncate text-ink-2">{f.label}</span>
            <span className="h-2 rounded-[2px] bg-sunk" aria-hidden="true">
              <span className="block h-full rounded-[2px] bg-ink-2" style={{ width: `${(f.count / (f.of || 1)) * 100}%` }} />
            </span>
            <span className="text-right tabular-nums text-ink">{f.count}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}
