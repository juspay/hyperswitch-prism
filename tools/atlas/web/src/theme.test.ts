import { readFileSync } from 'node:fs'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { colorFor, dashFor, resolveColor, typeColor } from './theme'
import type { FamilyId } from './types'

// Read from disk: vitest hands every .css import (?raw included) to tests as an empty string.
const css = readFileSync(new URL('./theme.css', import.meta.url), 'utf8')

// The 20 named payment types in catalog order (plan Global Constraints), with their families.
const NAMED: [string, FamilyId][] = [
  ['guest-auto', 'one_time'], ['guest-manual', 'one_time'], ['onetime-auto', 'one_time'], ['onetime-manual', 'one_time'],
  ['cit-nonzero-manual', 'mandate_setup'], ['cit-nonzero-auto', 'mandate_setup'],
  ['cit-zero-auto', 'mandate_setup'], ['cit-zero-manual', 'mandate_setup'],
  ['repeat-cit', 'recurring'], ['mit-mandate-id', 'recurring'], ['mit-nti', 'recurring'], ['mit-nt-nti', 'recurring'],
  ['incremental-auth', 'capture'], ['partial-capture', 'capture'], ['overcapture', 'capture'],
  ['threeds', 'authentication'], ['external-3ds', 'authentication'],
  ['wallet-connector-decrypt', 'wallet'], ['wallet-hs-decrypt', 'wallet'], ['wallet-merchant-decrypt', 'wallet'],
]

// colorFor's index is the type's position within its family.
const withIndex = NAMED.map(([id, family], i) => ({
  id, family, index: NAMED.slice(0, i).filter(([, f]) => f === family).length,
}))

// Custom properties declared in theme.css: light on :root, dark overrides under prefers-color-scheme: dark.
const [lightCss, darkCss] = css.split('@media (prefers-color-scheme: dark)')
const declared = (block: string) => new Map([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(m => [m[1], m[2].trim()]))
const LIGHT = declared(lightCss)
const DARK = new Map([...LIGHT, ...declared(darkCss ?? '')])

/** The hex a colorFor() value paints with in one mode (follows var() references). */
function paint(value: string, vars: Map<string, string>): string {
  for (let depth = 0; depth < 5; depth++) {
    const ref = /^var\(--([\w-]+)\)$/.exec(value)
    if (!ref) return value
    value = vars.get(ref[1]) ?? `missing --${ref[1]}`
  }
  return value
}

describe('colorFor', () => {
  it.each([['light', LIGHT], ['dark', DARK]] as const)('paints all 20 named types in distinct colours (%s)', (_, vars) => {
    const painted = withIndex.map(t => paint(colorFor(t, t.index), vars))
    for (const p of painted) expect(p).toMatch(/^#[0-9a-f]{6}$/i)
    expect(new Set(painted.map(p => p.toLowerCase())).size).toBe(20)
  })

  it('returns the same colour for the same (type, index), whatever was asked before', () => {
    const forward = withIndex.map(t => colorFor(t, t.index))
    const backward = [...withIndex].reverse().map(t => colorFor({ ...t }, t.index)).reverse()
    expect(backward).toEqual(forward)
  })

  it('draws found-in-code lines grey and dashed, named lines solid', () => {
    const rgb = (hex: string) => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16))
    const grey = (hex: string) => { const [r, g, b] = rgb(hex); return Math.max(r, g, b) - Math.min(r, g, b) < 24 }
    // a family this build doesn't know (catalog grew, theme didn't) still draws, as a found-in-code line
    for (const family of ['discovered', 'loyalty'] as FamilyId[]) {
      for (const vars of [LIGHT, DARK]) expect(grey(paint(colorFor({ family }, 0), vars))).toBe(true)
      expect(dashFor({ family })).toMatch(/^\d+ \d+$/)
    }
    for (const t of withIndex) expect(dashFor(t)).toBeUndefined()
  })
})

describe('typeColor', () => {
  // atlas.payment_types in real catalog order, and a few discovered items
  const ATLAS = {
    payment_types: NAMED.map(([id, family]) => ({ id, family })),
    discovered: [{ id: 'enum:CaptureMethod.MANUAL_MULTIPLE' }, { id: 'flag:request_extended_authorization' },
      { id: 'rpc:PaymentService.TokenAuthorize' }],
  }
  // each type's position within its family, counted by hand from the catalog
  const PLACE: Record<string, number> = {
    'guest-auto': 0, 'guest-manual': 1, 'onetime-auto': 2, 'onetime-manual': 3,
    'cit-nonzero-manual': 0, 'cit-nonzero-auto': 1, 'cit-zero-auto': 2, 'cit-zero-manual': 3,
    'repeat-cit': 0, 'mit-mandate-id': 1, 'mit-nti': 2, 'mit-nt-nti': 3,
    'incremental-auth': 0, 'partial-capture': 1, 'overcapture': 2,
    'threeds': 0, 'external-3ds': 1,
    'wallet-connector-decrypt': 0, 'wallet-hs-decrypt': 1, 'wallet-merchant-decrypt': 2,
  }

  it('gives each named type the colour of its place in its family', () => {
    for (const [id, family] of NAMED) expect(typeColor(ATLAS, id), id).toBe(colorFor({ family }, PLACE[id]))
  })

  it.each([['light', LIGHT], ['dark', DARK]] as const)('is stable and distinct across all 20 named types (%s)', (_, vars) => {
    const forward = NAMED.map(([id]) => typeColor(ATLAS, id))
    expect([...NAMED].reverse().map(([id]) => typeColor(ATLAS, id)).reverse()).toEqual(forward)
    expect(new Set(forward.map(c => paint(c, vars))).size).toBe(20)
  })

  it('colours a found-in-code item by its place among them, and an unknown id grey', () => {
    expect(typeColor(ATLAS, 'flag:request_extended_authorization')).toBe(colorFor({ family: 'discovered' }, 1))
    expect(typeColor(ATLAS, 'no-such-type')).toBe(colorFor({ family: 'discovered' }, 0))
  })
})

describe('resolveColor', () => {
  afterEach(() => { vi.unstubAllGlobals() })
  // getComputedStyle stand-in: custom properties keep the whitespace after the colon, as browsers report them
  const computed = (props: Record<string, string>) => vi.fn(() => ({ getPropertyValue: (name: string) => props[name] ?? '' }))

  it('reads a var() off the element it is given', () => {
    const style = computed({ '--line-wallet-2': ' #9b62d4' })
    vi.stubGlobal('getComputedStyle', style)
    const el = {} as Element
    expect(resolveColor('var(--line-wallet-2)', el)).toBe('#9b62d4')
    expect(style).toHaveBeenCalledWith(el)
  })

  it('passes concrete colours and unknown variables through unchanged', () => {
    vi.stubGlobal('getComputedStyle', computed({}))
    expect(resolveColor('#123456', {} as Element)).toBe('#123456')
    expect(resolveColor('var(--line-nope-1)', {} as Element)).toBe('var(--line-nope-1)')
  })
})

/** WCAG 2 contrast ratio of two #rrggbb colours. */
function contrast(a: string, b: string): number {
  const luminance = (hex: string) => {
    const [r, g, bl] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map(c => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl
  }
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

describe('line colours', () => {
  // WCAG 1.4.11: a metro line is the primary graphic, so every step of every ramp must stand out from the page.
  it.each([['light', LIGHT], ['dark', DARK]] as const)('every line reaches 3:1 against the page background (%s)', (_, vars) => {
    const page = paint('var(--surface)', vars)
    const lines = [...vars].filter(([name]) => name.startsWith('line-'))
    expect(lines).toHaveLength(28) // 7 families x 4 steps: the parse found them all
    const faint = lines.filter(([, hex]) => contrast(hex, page) < 3).map(([n, hex]) => `${n} ${hex} ${contrast(hex, page).toFixed(2)}:1`)
    expect(faint).toEqual([])
  })
})
