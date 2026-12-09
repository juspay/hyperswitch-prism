import type { ElementDefinition } from 'cytoscape'
import { pmState } from '../support'
import { typeColor } from '../theme'
import type { Atlas } from '../types'

export type NodeKind = 'st' | 'pt' | 'auth' | 'fmt' | 'pmf' | 'cn'

const AUTH_LABEL: Record<string, string> = {
  basic: 'Basic auth', bearer: 'Bearer token', oauth: 'OAuth', api_key_header: 'API key header',
  multi_header: 'Several credential headers',
  signed: 'Signed request', body: 'Key in body', query: 'Key in query', unknown: 'Auth unknown',
}
const FORMAT_LABEL: Record<string, string> = {
  json: 'JSON', form: 'Form', xml: 'XML', multipart: 'Multipart', other: 'Other format', none: 'No body',
}

/**
 * The search option a search box's text commits to, or undefined. Text must equal an option (any case). An explicit
 * commit (Enter, or a datalist selection) takes it at once; plain typing takes it only when no other option starts with
 * it, so "Worldpay" waits while "WorldpayVantiv" is still being typed.
 */
export function searchCommit(text: string, options: readonly string[], how: 'enter' | 'select' | 'type'): string | undefined {
  const t = text.trim().toLowerCase()
  const hit = options.find(o => o.toLowerCase() === t)
  if (!hit || how !== 'type') return hit
  return options.some(o => o !== hit && o.toLowerCase().startsWith(t)) ? undefined : hit
}

/**
 * The knowledge graph's elements. Node ids are prefixed by kind (st:, pt:, auth:, fmt:, pmf:, cn:). Connectors appear only
 * when listed in `connectors`. `color` is a CSS value that may be var(): resolve it before Cytoscape sees it.
 * With `focus`, everything outside the focus node's closed neighbourhood (and every edge not touching it) is "faded".
 */
export function buildGraph(a: Atlas, o: { focus?: string; connectors: string[] }): ElementDefinition[] {
  const els: ElementDefinition[] = []
  const nodes = new Set<string>()
  const edges = new Set<string>()
  const node = (kind: NodeKind, key: string, label: string, color?: string) => {
    const id = `${kind}:${key}`
    if (nodes.has(id)) return
    nodes.add(id)
    els.push({ group: 'nodes', data: { id, kind, label, ...(color && { color }) } })
  }
  const edge = (source: string, target: string, opts: { key?: string; color?: string; optional?: boolean } = {}) => {
    const id = `${source}->${target}${opts.key ? `@${opts.key}` : ''}`
    if (!nodes.has(source) || !nodes.has(target) || edges.has(id)) return // Cytoscape throws on a duplicate id
    edges.add(id)
    els.push({
      group: 'edges', data: { id, source, target, ...(opts.color && { color: opts.color }) },
      ...(opts.optional && { classes: 'optional' }),
    })
  }

  for (const s of a.stations) node('st', s.id, s.label)
  for (const t of a.payment_types) node('pt', t.id, t.name, typeColor(a, t.id))
  for (const scheme of new Set(a.connectors.map(c => c.auth.scheme)))
    node('auth', scheme, AUTH_LABEL[scheme] ?? scheme)
  for (const f of new Set(a.connectors.flatMap(c => c.formats))) node('fmt', f, FORMAT_LABEL[f] ?? f)
  for (const f of a.pm_families) node('pmf', f.id, f.label)

  for (const t of a.payment_types) {
    const color = typeColor(a, t.id)
    t.steps.forEach((step, i) => {
      edge(`pt:${t.id}`, `st:${step.station}`, { color, optional: step.optional })
      const next = t.steps[i + 1]
      if (next)
        edge(`st:${step.station}`, `st:${next.station}`, { key: t.id, color, optional: step.optional || next.optional })
    })
  }

  for (const c of a.connectors.filter(c => o.connectors.includes(c.id))) {
    const cn = `cn:${c.id}`
    node('cn', c.id, c.name)
    for (const [st, cs] of Object.entries(c.stations)) if (cs.status === 'implemented') edge(cn, `st:${st}`)
    edge(cn, `auth:${c.auth.scheme}`)
    for (const f of c.formats) edge(cn, `fmt:${f}`)
    const authorize = c.stations['PaymentService.Authorize']
    if (authorize)
      for (const f of a.pm_families)
        if (f.pms.some(p => pmState(authorize, p.id) === 'works')) edge(cn, `pmf:${f.id}`)
  }

  if (o.focus && nodes.has(o.focus)) {
    const lit = new Set([o.focus])
    for (const e of els) {
      if (e.data.source === o.focus) lit.add(e.data.target as string)
      if (e.data.target === o.focus) lit.add(e.data.source as string)
    }
    for (const e of els) {
      const on = e.group === 'nodes' ? lit.has(e.data.id!) : e.data.source === o.focus || e.data.target === o.focus
      if (!on) e.classes = [e.classes, 'faded'].filter(Boolean).join(' ')
    }
  }
  return els
}
