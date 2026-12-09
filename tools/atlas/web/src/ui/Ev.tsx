import type { Ev as Evidence } from '../types'

// strongest evidence first
export const EV_LABEL: Record<Evidence, string> = {
  ran: 'ran the code (field-probe)',
  tested: 'covered by regression tests',
  declared: 'declared in source',
  inferred: 'inferred, check the source link',
}

// Weight follows strength of evidence: filled > solid outline > hairline > dashed.
const LOOK: Record<Evidence, string> = {
  ran: 'border-ink bg-ink text-surface',
  tested: 'border-ink text-ink',
  declared: 'border-control text-ink-2',
  inferred: 'border-dashed border-control text-muted',
}

/** A small provenance badge for one fact. */
export function Ev({ ev }: { ev: Evidence }) {
  return (
    <span title={EV_LABEL[ev]}
      className={`inline-block rounded-[3px] border px-1 font-condensed text-[11px] leading-[15px] font-medium ${LOOK[ev]}`}>
      <span aria-hidden="true">{ev}</span>
      <span className="sr-only">{EV_LABEL[ev]}</span>
    </span>
  )
}
