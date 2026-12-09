import type { Discovered, FamilyId, PaymentType } from './types'

const FAMILIES = new Set<string>(['one_time', 'mandate_setup', 'recurring', 'capture', 'authentication', 'wallet', 'discovered'])

// The ramp step (theme.css --line-<family>-<1..4>, 1 = lightest) each member of a family takes, in catalog order:
// neighbouring lines sit two or more steps apart, and no step 1 sits at a boundary between named families (dark step 1
// is above the categorical lightness band). capture ends on its darkest amber so authentication's first, light red differs
// from it in lightness: the cue red and amber keep for red-green colour-blind readers.
const ORDER = [2, 4, 1, 3]
const FAMILY_ORDER: Partial<Record<FamilyId, number[]>> = { capture: [3, 1, 4, 2] }

/** The ramp a payment type draws from; a family theme.css doesn't know draws grey rather than not at all. */
const ramp = (type: Pick<PaymentType, 'family'>) => (FAMILIES.has(type.family) ? type.family : 'discovered')

/**
 * A payment type's line colour, as a CSS var() that follows light / dark mode.
 * `index` is the type's position within its family (0-based, catalog order); discovered items pass their own
 * running index. Views call typeColor(), which works the index out from atlas order. Found-in-code lines are grey:
 * pair them with dashFor().
 */
export function colorFor(type: Pick<PaymentType, 'family'>, index: number): string {
  const family = ramp(type)
  const order = FAMILY_ORDER[family] ?? ORDER
  // ponytail: a 5th member of a family repeats a step; give the ramp a 5th step when a family outgrows 4
  return `var(--line-${family}-${order[index % order.length]})`
}

/**
 * The line colour of a payment type or found-in-code item, by id: the one place views get it, so they all agree.
 * Its place in its family follows atlas order (atlas.payment_types, or atlas.discovered); an unknown id draws grey.
 */
export function typeColor(
  atlas: { payment_types: readonly Pick<PaymentType, 'id' | 'family'>[]; discovered: readonly Pick<Discovered, 'id'>[] },
  typeId: string,
): string {
  const type = atlas.payment_types.find(t => t.id === typeId)
  if (!type) return colorFor({ family: 'discovered' }, Math.max(0, atlas.discovered.findIndex(d => d.id === typeId)))
  return colorFor(type, atlas.payment_types.filter(t => t.family === type.family).indexOf(type))
}

/**
 * A concrete colour for a CSS colour value, for consumers that can't read var() (Cytoscape): var(--x) is read off
 * `el` (default :root); anything else, or a variable nothing defines, passes through. Resolve again after the
 * colour scheme changes.
 */
export function resolveColor(cssValue: string, el: Element = document.documentElement): string {
  const name = /^var\((--[\w-]+)\)$/.exec(cssValue.trim())?.[1]
  return (name && getComputedStyle(el).getPropertyValue(name).trim()) || cssValue
}

/** SVG stroke-dasharray for a payment type's line: dashed when found in code, solid (undefined) when named. */
export function dashFor(type: Pick<PaymentType, 'family'>): string | undefined {
  return ramp(type) === 'discovered' ? '6 4' : undefined
}
