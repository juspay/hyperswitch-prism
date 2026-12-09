import type { ConnectorStation, SupportState } from './types'

/**
 * One connector's state at one pm-aware station for one payment method, as the model decided it (pm_states): a probe
 * gap is already "unknown" there (R36). A pm the probe never ran is "unknown".
 */
export function pmState(cs: ConnectorStation, pm: string): SupportState {
  return cs.pm_states?.[pm] ?? 'unknown'
}

/** A connector's state at a station, as the model decided it (I2): per pm where the probe runs per pm. */
export function stationState(cs: ConnectorStation | undefined, pm: string): SupportState {
  if (!cs) return 'unknown'
  return cs.pm_states ? pmState(cs, pm) : cs.state ?? 'unknown'
}
