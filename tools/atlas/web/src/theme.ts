import type { FamilyId, PaymentType } from './types'

const FAMILIES = new Set<string>(['one_time', 'mandate_setup', 'recurring', 'capture', 'authentication', 'wallet', 'discovered'])

// The ramp step (theme.css --line-<family>-<1..4>, 1 = lightest) each member of a family takes, in catalog order:
// neighbouring lines sit two or more steps apart. authentication starts dark so its first line differs in lightness
// from capture's last (the lightest amber): lightness is the cue red and amber keep for red-green colour-blind readers.
const ORDER = [2, 4, 1, 3]
const FAMILY_ORDER: Partial<Record<FamilyId, number[]>> = { authentication: [3, 1, 4, 2] }

/** The ramp a payment type draws from; a family theme.css doesn't know draws grey rather than not at all. */
const ramp = (type: Pick<PaymentType, 'family'>) => (FAMILIES.has(type.family) ? type.family : 'discovered')

/**
 * A payment type's line colour, as a CSS var() that follows light / dark mode.
 * `index` is the type's position within its family (0-based, catalog order); discovered items pass their own
 * running index. Found-in-code lines are grey: pair them with dashFor().
 */
export function colorFor(type: Pick<PaymentType, 'family'>, index: number): string {
  const family = ramp(type)
  const order = FAMILY_ORDER[family] ?? ORDER
  // ponytail: a 5th member of a family repeats a step; give the ramp a 5th step when a family outgrows 4
  return `var(--line-${family}-${order[index % order.length]})`
}

/** SVG stroke-dasharray for a payment type's line: dashed when found in code, solid (undefined) when named. */
export function dashFor(type: Pick<PaymentType, 'family'>): string | undefined {
  return ramp(type) === 'discovered' ? '6 4' : undefined
}
