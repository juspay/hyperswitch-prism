import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { colorFor, dashFor } from './theme'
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
