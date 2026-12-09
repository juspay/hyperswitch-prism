import type { ConnectorStation, SupportState } from './types'

/**
 * One connector's state at one pm-aware station for one payment method. A pm in probe_gaps is a refusal the probe
 * can't judge, so it is "unknown" whatever pms says (R36): never show ✕ for it.
 */
export function pmState(cs: ConnectorStation, pm: string): SupportState {
  if (cs.probe_gaps?.includes(pm)) return 'unknown'
  const probe = cs.pms?.[pm]
  if (probe === 'supported') return 'works'
  if (probe === 'not_implemented' || probe === 'not_supported') return 'no'
  return 'unknown'
}

/** A connector's state at a station: per pm where the probe runs per pm, else from the implementation status. */
export function stationState(cs: ConnectorStation | undefined, pm: string): SupportState {
  if (!cs || cs.status === 'unknown') return 'unknown'
  if (cs.status !== 'implemented') return 'no'
  return cs.pms ? pmState(cs, pm) : 'works'
}
