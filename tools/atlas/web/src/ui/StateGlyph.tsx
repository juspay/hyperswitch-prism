import type { ReactNode } from 'react'
import type { SupportState } from '../types'

export const STATE_LABEL: Record<SupportState, string> = {
  works: 'works',
  same: 'works, same request as base',
  no: 'not supported',
  unknown: 'unknown',
}

// ● ◑ ✕ ? drawn on one 16-unit grid, so the four read at the same size in any font.
const SHAPE: Record<SupportState, ReactNode> = {
  works: <circle cx="8" cy="8" r="6.5" fill="currentColor" />,
  same: (
    <>
      <circle cx="8" cy="8" r="5.75" fill="none" stroke="currentColor" strokeWidth="1.5" />
      <path d="M8 2.25a5.75 5.75 0 0 1 0 11.5z" fill="currentColor" />
    </>
  ),
  no: <path d="M3.5 3.5l9 9m0-9l-9 9" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />,
  unknown: (
    <>
      <circle cx="8" cy="8" r="5.75" fill="none" stroke="currentColor" strokeWidth="1.5" />
      <path d="M6.1 6.5a1.95 1.95 0 1 1 2.75 1.78c-.52.24-.85.62-.85 1.17v.25" fill="none" stroke="currentColor"
        strokeWidth="1.5" strokeLinecap="round" />
      <circle cx="8" cy="11.6" r=".95" fill="currentColor" />
    </>
  ),
}

/**
 * A support state as ● works, ◑ same request as base, ✕ not supported, ? unknown.
 * Coloured by state unless `color` is given (e.g. a line colour on the metro). A pm in a station's probe_gaps is
 * "unknown", never "no": pass state="unknown" for it.
 */
export function StateGlyph({ state, size = 14, color }: { state: SupportState; size?: number; color?: string }) {
  return (
    <svg role="img" aria-label={STATE_LABEL[state]} width={size} height={size} viewBox="0 0 16 16"
      className="inline-block shrink-0 align-[-0.15em]" style={{ color: color ?? `var(--state-${state})` }}>
      <title>{STATE_LABEL[state]}</title>
      {SHAPE[state]}
    </svg>
  )
}
