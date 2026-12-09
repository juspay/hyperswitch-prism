import cytoscape, { type Core, type ElementDefinition, type LayoutOptions, type StylesheetJson } from 'cytoscape'
import fcose from 'cytoscape-fcose'
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useSelection } from '../state'
import { resolveColor } from '../theme'
import type { Atlas } from '../types'
import { buildGraph, searchCommit, type NodeKind } from './graph'

cytoscape.use(fcose)

const DARK = '(prefers-color-scheme: dark)'
const REDUCED = '(prefers-reduced-motion: reduce)'
const subscribeScheme = (cb: () => void) => {
  const mq = matchMedia(DARK)
  mq.addEventListener('change', cb)
  return () => mq.removeEventListener('change', cb)
}
const isDark = () => matchMedia(DARK).matches

/** Shape per node kind: the legend and the stylesheet read this one table. */
const KINDS: { kind: NodeKind; label: string; shape: string }[] = [
  { kind: 'pt', label: 'Payment type', shape: 'ellipse' },
  { kind: 'st', label: 'Prism call', shape: 'round-rectangle' },
  { kind: 'cn', label: 'Connector', shape: 'round-rectangle' },
  { kind: 'pmf', label: 'Payment-method family', shape: 'round-tag' },
  { kind: 'auth', label: 'Auth scheme', shape: 'diamond' },
  { kind: 'fmt', label: 'Wire format', shape: 'hexagon' },
]

function stylesheet(): StylesheetJson {
  const v = (name: string) => resolveColor(`var(--${name})`)
  const [ink, ink2, muted, surface, field, sunk, control] = ['ink', 'ink-2', 'muted', 'surface', 'field', 'sunk', 'control'].map(v)
  return [
    {
      selector: 'node',
      style: {
        label: 'data(label)', 'font-family': 'Barlow Semi Condensed, Barlow, system-ui, sans-serif', 'font-size': 14,
        color: ink, 'text-valign': 'bottom', 'text-margin-y': 4, 'text-wrap': 'wrap', 'text-max-width': '140px',
        'text-background-color': surface, 'text-background-opacity': 0.85, 'text-background-padding': '1px',
        'text-background-shape': 'roundrectangle', 'background-color': field, 'border-width': 1.5, 'border-color': ink2,
        width: 18, height: 18,
      },
    },
    ...KINDS.map(k => ({ selector: `node[kind = "${k.kind}"]`, style: { shape: k.shape } }) as StylesheetJson[number]),
    { selector: 'node[kind = "st"]', style: { width: 26, height: 12, 'border-color': ink, 'border-width': 2 } },
    { selector: 'node[kind = "pt"]', style: { width: 22, height: 22, 'background-color': 'data(color)', 'border-width': 0, 'font-weight': 600 } },
    { selector: 'node[kind = "cn"]', style: { width: 34, height: 18, 'background-color': ink, 'border-width': 0, 'font-size': 16, 'font-weight': 700 } },
    { selector: 'node[kind = "auth"], node[kind = "fmt"], node[kind = "pmf"]', style: { 'background-color': sunk, 'border-color': muted, color: ink2 } },
    {
      selector: 'edge',
      style: { width: 1.25, 'line-color': control, 'curve-style': 'bezier', opacity: 0.7 },
    },
    {
      selector: 'edge[color]',
      style: { width: 2.5, 'line-color': 'data(color)', opacity: 0.9, 'target-arrow-shape': 'triangle', 'target-arrow-color': 'data(color)', 'arrow-scale': 0.7 },
    },
    { selector: 'edge.optional', style: { 'line-style': 'dashed', 'line-dash-pattern': [6, 4] } },
    { selector: '.faded', style: { opacity: 0.1, 'text-opacity': 0.15 } },
    { selector: 'node.focus', style: { 'border-width': 3, 'border-color': ink, 'underlay-color': ink, 'underlay-opacity': 0.12, 'underlay-padding': 6 } },
    { selector: 'node:active', style: { 'overlay-opacity': 0 } },
  ]
}

/** Elements with var() colours made concrete for Cytoscape (it can't read CSS variables). */
const resolved = (els: ElementDefinition[]) =>
  els.map(e => (e.data.color ? { ...e, data: { ...e.data, color: resolveColor(e.data.color) } } : e))

/** The knowledge graph: calls, types, auth schemes, formats, pm families, and the connectors you add. */
export default function Explore({ atlas }: { atlas: Atlas }) {
  const { connector, set } = useSelection()
  const [added, setAdded] = useState<string[]>(connector ? [connector] : [])
  const [miss, setMiss] = useState<string>() // text Enter found nothing for
  const [focus, setFocus] = useState<string>()
  const [query, setQuery] = useState('')
  const dark = useSyncExternalStore(subscribeScheme, isDark)
  const box = useRef<HTMLDivElement>(null)
  const cy = useRef<Core>(null)
  const elementKey = useRef('')
  const focusRef = useRef(focus)
  focusRef.current = focus

  // The app's selected connector joins the graph and stays until its chip's × takes it off.
  useEffect(() => {
    if (connector) setAdded(a => (a.includes(connector) ? a : [...a, connector]))
  }, [connector])
  const shown = added
  const elements = useMemo(() => resolved(buildGraph(atlas, { connectors: shown, focus })),
    [atlas, shown, focus, dark]) // dark: re-resolve var() colours when the scheme flips
  // A focus whose node left the graph (its connector was taken off) is no focus.
  useEffect(() => {
    if (focus && !elements.some(e => e.data.id === focus)) setFocus(undefined)
  }, [elements, focus])

  const options = useMemo(() => {
    const m = new Map<string, string>()
    for (const c of atlas.connectors) m.set(c.name, `cn:${c.id}`)
    for (const t of atlas.payment_types) m.set(t.name, `pt:${t.id}`)
    for (const s of atlas.stations) m.set(s.id, `st:${s.id}`)
    return m
  }, [atlas])
  const optionNames = useMemo(() => [...options.keys()], [options])

  /** Fit the view to a node and its neighbours. */
  const reveal = (id: string) => {
    const n = cy.current?.$id(id)
    if (n?.nonempty()) cy.current!.animate({ fit: { eles: n.closedNeighborhood(), padding: 60 }, duration: 400 })
  }

  const pick = (id: string) => {
    const [kind, key] = [id.slice(0, id.indexOf(':')), id.slice(id.indexOf(':') + 1)]
    setFocus(id)
    if (kind === 'cn') set({ connector: key })
    if (kind === 'pt') set({ typeId: key })
    if (kind === 'st') set({ station: key })
  }
  const pickRef = useRef(pick)
  pickRef.current = pick

  // Mount Cytoscape once.
  useEffect(() => {
    const c = cytoscape({ container: box.current, style: stylesheet(), minZoom: 0.15, maxZoom: 3 })
    cy.current = c
    c.on('tap', 'node', e => pickRef.current(e.target.id()))
    c.on('dbltap', e => {
      if (e.target === c) setFocus(undefined)
    })
    const ro = new ResizeObserver(() => c.resize())
    ro.observe(box.current!)
    return () => {
      ro.disconnect()
      c.destroy()
      cy.current = null
      elementKey.current = ''
    }
  }, [])

  useEffect(() => {
    cy.current?.style(stylesheet()).update()
  }, [dark])

  // New element set: swap the changed elements and re-layout. Same set: only update data and classes.
  useEffect(() => {
    const c = cy.current
    if (!c) return
    const key = elements.map(e => e.data.id).sort().join('\n')
    if (key === elementKey.current) {
      c.batch(() => {
        for (const e of elements) c.$id(e.data.id!).data(e.data).classes(e.classes ?? '')
        c.nodes().removeClass('focus')
        if (focus) c.$id(focus).addClass('focus')
      })
      return
    }
    const first = elementKey.current === ''
    elementKey.current = key
    const ids = new Set(elements.map(e => e.data.id))
    c.batch(() => {
      c.elements().filter(e => !ids.has(e.id())).remove()
      const fresh = c.add(elements.filter(e => c.$id(e.data.id!).empty()))
      for (const e of elements) c.$id(e.data.id!).classes(e.classes ?? '')
      if (focus) c.$id(focus).addClass('focus')
      // A new node starts among the neighbours it already has, so the layout moves it a little rather than far.
      if (!first)
        for (const n of fresh.nodes()) {
          const near = n.neighborhood('node').difference(fresh)
          if (near.nonempty()) {
            const bb = near.boundingBox()
            n.position({ x: (bb.x1 + bb.x2) / 2, y: (bb.y1 + bb.y2) / 2 })
          }
        }
    })
    const animate = !matchMedia(REDUCED).matches
    c.layout({
      name: 'fcose', quality: first ? 'default' : 'proof', randomize: first, animate, animationDuration: 700,
      fit: !focusRef.current, padding: 40, nodeDimensionsIncludeLabels: true, packComponents: false,
      nodeRepulsion: () => 9000, idealEdgeLength: () => 80, nodeSeparation: 90,
      stop: () => focusRef.current && reveal(focusRef.current),
    } as LayoutOptions).run()
  }, [elements]) // focus arrives through elements' classes

  const onSearch = (text: string, how: 'enter' | 'select' | 'type') => {
    const hit = searchCommit(text, optionNames, how)
    setMiss(how === 'enter' && !hit && text.trim() ? text.trim() : undefined)
    if (!hit) return setQuery(text)
    const id = options.get(hit)!
    setQuery('')
    if (id.startsWith('cn:')) setAdded(a => (a.includes(id.slice(3)) ? a : [...a, id.slice(3)]))
    pick(id)
    reveal(id) // already on the graph; a new connector is revealed when its layout stops
  }
  const remove = (id: string) => {
    setAdded(a => a.filter(x => x !== id))
    if (connector === id) set({ connector: undefined })
  }
  const name = (id: string) => atlas.connectors.find(c => c.id === id)?.name ?? id

  return (
    <div className="flex h-full flex-col">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-rule px-5 py-2.5">
        <form role="search" onSubmit={e => { e.preventDefault(); onSearch(query, 'enter') }} className="flex items-center gap-2">
          <label htmlFor="kg-search" className="sr-only">Find a connector, payment type or prism call</label>
          {/* A datalist pick fires a plain Event (Chrome) or inputType insertReplacementText (Firefox); typing is an InputEvent. */}
          <input id="kg-search" type="search" list="kg-options" value={query} autoComplete="off" spellCheck={false}
            onChange={e => {
              const ne = e.nativeEvent
              const select = !(ne instanceof InputEvent) || ne.inputType === 'insertReplacementText'
              onSearch(e.target.value, select ? 'select' : 'type')
            }}
            placeholder="Find a connector, type or call" aria-describedby={miss ? 'kg-miss' : undefined}
            className="h-8 w-72 rounded-[4px] border border-control bg-field px-2 text-sm text-ink placeholder:text-muted" />
          <datalist id="kg-options">
            {optionNames.map(k => <option key={k} value={k} />)}
          </datalist>
          {miss && <p id="kg-miss" role="status" className="text-xs text-warn-ink">Nothing is named “{miss}”.</p>}
        </form>
        {shown.length > 0 && (
          <ul aria-label="Connectors on the graph" className="flex flex-wrap gap-1.5">
            {shown.map(id => (
              <li key={id} className="flex h-7 items-center gap-1 rounded-[4px] bg-ink pr-1 pl-2 text-sm font-semibold text-surface">
                {name(id)}
                <button type="button" onClick={() => remove(id)} aria-label={`Take ${name(id)} off the graph`}
                  className="grid size-5 place-items-center rounded-[3px] hover:bg-ink-2">×</button>
              </li>
            ))}
          </ul>
        )}
        <p className="text-xs text-muted">
          {focus ? 'Double-tap empty space to show everything again.' : 'Tap a node to light up what it connects to.'}
        </p>
        <button type="button" onClick={() => cy.current?.animate({ fit: { eles: cy.current.elements(), padding: 40 }, duration: 400 })}
          className="ml-auto h-8 rounded-[4px] border border-control bg-field px-3 text-sm font-medium text-ink hover:bg-sunk">
          Fit
        </button>
      </div>
      <div className="relative min-h-0 flex-1">
        {/* h-full, not absolute: cytoscape forces its container to position: relative */}
        <div ref={box} className="h-full w-full" aria-label="Knowledge graph" role="img" />
        <Legend />
      </div>
    </div>
  )
}

function Legend() {
  const glyph = (kind: NodeKind) => {
    const common = { strokeWidth: 1.5, style: { stroke: 'var(--ink-2)', fill: 'var(--sunk)' } }
    switch (kind) {
      case 'pt': return <circle cx="8" cy="8" r="6" style={{ fill: 'var(--line-one_time-2)' }} />
      case 'st': return <rect x="1.5" y="5" width="13" height="6" rx="2" strokeWidth={2} style={{ stroke: 'var(--ink)', fill: 'var(--field)' }} />
      case 'cn': return <rect x="0.5" y="4" width="15" height="8" rx="2" style={{ fill: 'var(--ink)' }} />
      case 'pmf': return <path d="M2 4h8l4 4-4 4H2z" {...common} />
      case 'auth': return <path d="M8 1.5 14.5 8 8 14.5 1.5 8z" {...common} />
      case 'fmt': return <path d="M4.5 2h7L15 8l-3.5 6h-7L1 8z" {...common} />
    }
  }
  return (
    <div className="pointer-events-none absolute bottom-3 left-3 rounded-[4px] border border-rule bg-surface/90 px-3 py-2 text-xs text-ink-2">
      <ul className="grid gap-1">
        {KINDS.map(k => (
          <li key={k.kind} className="flex items-center gap-2">
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">{glyph(k.kind)}</svg>
            {k.label}
          </li>
        ))}
        <li className="flex items-center gap-2">
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M1 8h14" strokeWidth="2" strokeDasharray="3 2" style={{ stroke: 'var(--ink-2)' }} />
          </svg>
          Optional step
        </li>
      </ul>
    </div>
  )
}
