import { useEffect, useState, type ReactNode } from 'react'
import { loadDetail } from '../data'
import { useSelection } from '../state'
import { pmState, stationState } from '../support'
import type { Atlas, Connector, ConnectorStation, Detail, Ev as Evidence, PaymentType, Src, Station } from '../types'
import { Ev } from '../ui/Ev'
import { STATE_LABEL, StateGlyph } from '../ui/StateGlyph'
import { codeLinks, prettyBody, sampleKey, swapBase, urlEv } from './format'

declare const __REPO_DIR__: string

type Tab = 'call' | 'request' | 'code' | 'tests'
const TABS: { id: Tab; label: string }[] = [
  { id: 'call', label: 'Call' },
  { id: 'request', label: 'Request' },
  { id: 'code', label: 'Code' },
  { id: 'tests', label: 'Tests' },
]
const STATUS_TEXT: Record<ConnectorStation['status'], string> = {
  implemented: 'implemented',
  stub: 'stub only',
  unsupported: 'not implemented',
  unknown: 'unknown',
}

// ponytail: one drawer, so one module-level opener; make it per-instance if a second inspector ever exists
let opener: Element | null = null

/**
 * Move focus into the open inspector, remembering the element it came from so Esc / Close can hand it back.
 * The drawer calls it when its station changes; a view calls it when the user re-activates the open station,
 * which changes no state. A no-op while no inspector is open.
 */
export function focusInspector() {
  const active = document.activeElement
  if (active && !active.closest('#inspector')) opener = active
  document.getElementById('insp-title')?.focus()
}

/** The step inspector: what a connector builder needs at one station, as a spec sheet. */
export function Inspector({ atlas, station }: { atlas: Atlas; station: string }) {
  const { connector, typeId, pm, set } = useSelection()
  const [tab, setTab] = useState<Tab>('call')
  const st = atlas.stations.find(s => s.id === station)
  const con = atlas.connectors.find(c => c.id === connector)
  // An authenticator has no payment-type roll-up (R39): it shows station facts only, in every tab.
  const type = con?.authenticator ? undefined : atlas.payment_types.find(t => t.id === typeId)

  // Opening (or switching station from outside the drawer) moves focus in; Esc / Close hands it back to the opener.
  useEffect(focusInspector, [station])
  const close = () => {
    set({ station: undefined })
    const back = opener
    if (back instanceof HTMLElement || back instanceof SVGElement) {
      if (back.isConnected) back.focus()
    }
  }
  const go = (i: number) => {
    const next = TABS[(i + TABS.length) % TABS.length].id
    setTab(next)
    document.getElementById(`insp-tab-${next}`)?.focus()
  }

  return (
    <aside id="inspector" aria-labelledby="insp-title" onKeyDown={e => { if (e.key === 'Escape') { e.stopPropagation(); close() } }}
      className="flex w-[34rem] max-w-full shrink-0 flex-col border-l border-rule bg-surface">
      <header className="border-b border-rule px-5 pt-4">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 id="insp-title" tabIndex={-1} className="text-xl leading-tight font-semibold outline-none">
              {st?.label ?? station}
            </h2>
            <p className="mt-0.5 font-mono text-[13px] text-ink-2">{station}</p>
          </div>
          <button type="button" onClick={close} aria-label="Close inspector (Esc)"
            className="rounded-[4px] border border-control px-2 py-0.5 text-sm text-ink-2 hover:text-ink">Close</button>
        </div>
        {con && <ConnectorLine atlas={atlas} con={con} station={station} pm={pm} />}
        <div role="tablist" aria-label="Inspector" className="mt-3 flex gap-5">
          {TABS.map((t, i) => (
            <button key={t.id} id={`insp-tab-${t.id}`} type="button" role="tab" aria-selected={tab === t.id}
              aria-controls="insp-panel" tabIndex={tab === t.id ? 0 : -1} onClick={() => setTab(t.id)}
              onKeyDown={e => {
                const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: TABS.length - 1 }[e.key]
                if (to !== undefined) { e.preventDefault(); go(to) }
              }}
              className="-mb-px border-b-[3px] border-transparent pb-2 text-[15px] font-medium text-ink-2 hover:text-ink aria-selected:border-ink aria-selected:text-ink">
              {t.label}
            </button>
          ))}
        </div>
      </header>
      <div key={`${station}|${connector}`} role="tabpanel" id="insp-panel" aria-labelledby={`insp-tab-${tab}`} className="min-h-0 flex-1 overflow-auto px-5 py-4">
        {!st ? <p className="text-sm text-ink-2">{station} is not in this map's stations.</p>
          : tab === 'call' ? <CallTab atlas={atlas} st={st} con={con} type={type} pm={pm} />
            : tab === 'request' ? <RequestTab atlas={atlas} st={st} con={con} pm={pm} />
              : tab === 'code' ? <CodeTab atlas={atlas} st={st} con={con} />
                : <TestsTab st={st} con={con} type={type} />}
      </div>
    </aside>
  )
}

function ConnectorLine({ atlas, con, station, pm }: { atlas: Atlas; con: Connector; station: string; pm: string }) {
  const cs = con.stations[station]
  const state = stationState(cs, pm)
  const pmName = atlas.pm_families.flatMap(f => f.pms).find(p => p.id === pm)?.label ?? pm
  return (
    <p className="mt-2 flex items-center gap-2 text-sm text-ink-2">
      <StateGlyph state={state} />
      <span><strong className="font-semibold text-ink">{con.name}</strong>: {cs ? STATUS_TEXT[cs.status] : 'no record'}
        {cs?.pms && `, ${pmName} ${pmState(cs, pm) === 'works' ? 'works' : STATE_LABEL[pmState(cs, pm)]}`}</span>
      {cs && <Ev ev={cs.ev} />}
    </p>
  )
}

// ── building blocks ──────────────────────────────────────────────────────────

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mb-5 last:mb-0">
      <h3 className="mb-1.5 font-condensed text-[13px] font-semibold text-ink">{title}</h3>
      <dl className="divide-y divide-rule border-y border-rule">{children}</dl>
    </section>
  )
}

/** One fact: a label, its value, and how we know it. */
function Fact({ k, ev, children }: { k: string; ev?: Evidence; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[7.5rem_1fr_auto] items-baseline gap-x-3 py-1.5 text-sm">
      <dt className="font-condensed text-[13px] text-muted">{k}</dt>
      <dd className="min-w-0 break-words text-ink">{children}</dd>
      <dd>{ev && <Ev ev={ev} />}</dd>
    </div>
  )
}

const Mono = ({ children }: { children: ReactNode }) => <code className="font-mono text-[13px]">{children}</code>

/** Long text (a station reason runs to ~560 chars) clamped to three lines, with a toggle. */
function Clamp({ text }: { text: string }) {
  const [open, setOpen] = useState(false)
  const long = text.length > 180
  return (
    <span className="block">
      <span className={long && !open ? 'line-clamp-3' : 'block'}>{text}</span>
      {long && (
        <button type="button" aria-expanded={open} onClick={() => setOpen(o => !o)}
          className="mt-0.5 text-[13px] text-ink-2 underline underline-offset-2 hover:text-ink">
          {open ? 'Show less' : 'Show all'}
        </button>
      )}
    </span>
  )
}

function CodeRef({ src, build }: { src: Src; build: Atlas['build'] }) {
  const { github, vscode } = codeLinks(src, build.repo_url, build.commit, __REPO_DIR__)
  return (
    <span className="flex flex-wrap items-baseline gap-x-3">
      <span className="font-mono text-[12.5px] break-all text-ink-2">{src.file}:{src.line}</span>
      <a href={github} target="_blank" rel="noreferrer" className="text-[13px] text-ink underline underline-offset-2 hover:no-underline">GitHub</a>
      <a href={vscode} className="text-[13px] text-ink underline underline-offset-2 hover:no-underline">VS Code</a>
    </span>
  )
}

function Empty({ children }: { children: ReactNode }) {
  return <p className="rounded-[4px] bg-sunk px-3 py-2.5 text-sm text-ink-2">{children}</p>
}

// ── tabs ─────────────────────────────────────────────────────────────────────

function CallTab({ atlas, st, con, type, pm }: { atlas: Atlas; st: Station; con?: Connector; type?: PaymentType; pm: string }) {
  const cs = con?.stations[st.id]
  const phase = atlas.phases.find(p => p.id === st.phase)?.label ?? st.phase
  // a type is judged at the selected pm when it applies, else at its own default pm (as the metro does)
  const typePm = type && (type.pms.includes(pm) ? pm : type.pms[0])
  const support = type && con ? con.support[type.id]?.[typePm!] : undefined
  const reason = type && con ? con.reasons[type.id]?.[typePm!] : undefined
  const stationName = (id: string | null) => atlas.stations.find(s => s.id === id)?.label ?? id
  return (
    <>
      <Section title="The call">
        <Fact k="RPC" ev={st.ev}><Mono>{st.id}</Mono></Fact>
        {st.aliases.length > 0 && <Fact k="Also called" ev={st.ev}>{st.aliases.join(', ')}</Fact>}
        <Fact k="Phase" ev={st.ev}>{phase}</Fact>
        <Fact k="Request" ev={st.ev}><Mono>{st.request}</Mono></Fact>
        <Fact k="Response" ev={st.ev}><Mono>{st.response}</Mono></Fact>
        <Fact k="What it does" ev={st.ev}>{st.description}</Fact>
      </Section>
      {cs && con && (
        <Section title={`${con.name} at this call`}>
          <Fact k="Status" ev={cs.ev}>
            <span className="flex items-center gap-1.5"><StateGlyph state={stationState(cs, pm)} />{STATUS_TEXT[cs.status]}</span>
          </Fact>
          {cs.reason && <Fact k="Why" ev={cs.ev}><Clamp text={cs.reason} /></Fact>}
          {cs.probe && <Fact k="Probe" ev="ran">{cs.probe.replace(/_/g, ' ')}</Fact>}
          {cs.probe_gaps && cs.probe_gaps.length > 0 && (
            <Fact k="Probe can't judge" ev="ran"><Clamp text={`${cs.probe_gaps.length} payment methods, shown as ?: ${cs.probe_gaps.join(', ')}`} /></Fact>
          )}
        </Section>
      )}
      {type && (
        <Section title={type.name}>
          {support && (
            <Fact k={con!.name} ev={reason?.ev}>
              <span className="flex items-center gap-1.5"><StateGlyph state={support} />{STATE_LABEL[support]}{typePm !== pm && ` (judged as ${typePm})`}</span>
              {reason?.text && <span className="mt-1 block text-ink-2"><Clamp text={reason.text} />
                {reason.station && <span className="text-muted"> At {stationName(reason.station)}.</span>}</span>}
              {reason?.src && <span className="mt-1 block"><CodeRef src={reason.src} build={atlas.build} /></span>}
            </Fact>
          )}
          <Fact k="Signal" ev={type.ev}>
            {type.signal.identifiers.length
              ? <>Differs from its base by <Mono>{type.signal.identifiers.join(', ')}</Mono> at {stationName(type.signal.station)}.
                If the connector reads none of them it is {STATE_LABEL[type.signal.missing]}.</>
              : 'No identifying fields: it is a base type.'}
          </Fact>
          {con && type.signal.identifiers.map(i => {
            const sig = con.signals[i]
            return sig && (
              <Fact key={i} k={i} ev={sig.ev}>
                {sig.read ? 'read' : sig.refused ? 'refused' : 'not named in code'}
                {sig.src && <span className="mt-0.5 block"><CodeRef src={sig.src} build={atlas.build} /></span>}
              </Fact>
            )
          })}
          {type.patch_station === st.id && (
            <Fact k="Patch keys" ev={type.ev}><Mono>{Object.keys(type.patch).join(', ') || 'none'}</Mono></Fact>
          )}
          {type.note && <Fact k="Note" ev={type.ev}>{type.note}</Fact>}
        </Section>
      )}
    </>
  )
}

function useDetail(id?: string) {
  const [state, setState] = useState<{ id: string; detail?: Detail; error?: string }>()
  useEffect(() => {
    if (!id) return
    let live = true
    loadDetail(id).then(
      detail => live && setState({ id, detail }),
      (e: unknown) => live && setState({ id, error: e instanceof Error ? e.message : String(e) }),
    )
    return () => { live = false }
  }, [id])
  return state?.id === id ? state : undefined
}

function RequestTab({ atlas, st, con, pm }: { atlas: Atlas; st: Station; con?: Connector; pm: string }) {
  const { env } = useSelection()
  const loaded = useDetail(con?.id)
  const [pick, setPick] = useState<string>()
  if (!con) return <Empty>Pick a connector to see the request it sends for {st.label}.</Empty>
  if (!loaded) return <Empty>Loading {con.name}'s samples…</Empty>
  if (loaded.error) return <Empty>{con.name}'s samples didn't load: {loaded.error}</Empty>

  const cs = con.stations[st.id]
  const byPm = loaded.detail!.samples[st.id] ?? {}
  const keys = Object.keys(byPm)
  const pmAware = !!cs?.pms || keys.some(k => k !== 'default')
  const key = sampleKey(pmAware, pick, pm)
  const sample = byPm[key]
  const pmOptions = pmAware ? [...new Set([key, ...keys, ...Object.keys(cs?.pms ?? {})])].sort() : []

  const pmSelect = pmAware && (
    <label className="mb-3 flex items-center gap-2 text-sm text-ink-2">
      Payment method
      <select value={key} onChange={e => setPick(e.target.value)}
        className="h-8 rounded-[4px] border border-control bg-field px-2 text-sm text-ink">
        {pmOptions.map(p => <option key={p} value={p}>{p}</option>)}
      </select>
      {cs?.pms && <StateGlyph state={pmState(cs, key)} />}
    </label>
  )
  if (!sample?.url) {
    const status = sample?.error ?? (pmAware ? cs?.pms?.[key] : cs?.probe) ?? 'not probed'
    // a probe gap is shown as ? (R36), so its status must not read as a verdict
    const why = cs?.probe_gaps?.includes(key) ? `${status}, a refusal the probe can't judge` : status
    return <>{pmSelect}<Empty>No sample: {why.replace(/_/g, ' ')}</Empty></>
  }

  // The probe ran with the development config: re-base its URL onto the chosen environment.
  const dev = con.base_urls.development ?? {}
  const target = con.base_urls[env] ?? {}
  const match = Object.keys(dev)
    .filter(k => target[k])
    .map(k => ({ k, url: swapBase(sample.url!, dev[k], target[k]) }))
    .filter(m => m.url)
    .sort((a, b) => dev[b.k].length - dev[a.k].length)[0]
  const url = match?.url ?? sample.url
  const baseSrc = match && con.base_url_srcs[env]?.[match.k]
  const authHeaders = (con.auth.header ?? '').toLowerCase().split(/,\s*/).filter(Boolean)
  const method = cs?.http_method ?? sample.method?.toUpperCase()

  return (
    <>
      {pmSelect}
      <Section title={`Request, ${env}`}>
        <Fact k="Method" ev={cs?.http_method ? cs.ev : 'ran'}><Mono>{method}</Mono></Fact>
        <Fact k="URL" ev={urlEv(!!match, env)}>
          <Mono>{url}</Mono>
          {url.includes('{{') && <span className="mt-0.5 block text-[13px] text-muted">Templated per merchant: the {'{{…}}'} part comes from the merchant's account.</span>}
          {!match && <span className="mt-0.5 block text-[13px] text-muted">As the probe sent it: its base didn't match the {env} config.</span>}
          {baseSrc && <span className="mt-0.5 block"><CodeRef src={baseSrc} build={atlas.build} /></span>}
        </Fact>
        <Fact k="Format" ev={cs?.ev ?? 'ran'}>{cs?.format ?? 'unknown'}</Fact>
        <Fact k="Auth" ev={con.auth.ev}>
          <span title={`Matched in the probe sample: ${con.auth.evidence}`}>
            {con.auth.template
              ? <mark className="rounded-[3px] bg-warn-bg px-1.5 py-0.5 font-mono text-[13px] text-warn-ink">{con.auth.template}</mark>
              : <span className="text-ink-2">{con.auth.scheme.replace(/_/g, ' ')}, no header shape ({con.auth.evidence})</span>}
          </span>
        </Fact>
      </Section>

      {sample.headers && (
        <section className="mb-5">
          <h3 className="mb-1.5 font-condensed text-[13px] font-semibold text-ink">Headers <Ev ev="ran" /></h3>
          <table className="w-full border-y border-rule font-mono text-[12.5px]">
            <tbody className="divide-y divide-rule">
              {Object.entries(sample.headers).map(([h, v]) => {
                const auth = authHeaders.includes(h.toLowerCase())
                return (
                  <tr key={h} className={auth ? 'bg-warn-bg text-warn-ink' : ''}>
                    <th scope="row" className="w-[40%] py-1 pr-3 pl-1 text-left align-top font-medium break-all">
                      {h}{auth && <span className="sr-only"> (auth header)</span>}
                    </th>
                    <td className="py-1 pr-1 break-all">{v}</td>
                  </tr>
                )
              })}
            </tbody>
          </table>
          <p className="mt-1 text-[12.5px] text-muted">Values are the probe's placeholders, shown verbatim.</p>
        </section>
      )}

      <section>
        <h3 className="mb-1.5 font-condensed text-[13px] font-semibold text-ink">Body <Ev ev="ran" /></h3>
        {sample.body
          ? <pre className="max-h-[28rem] overflow-auto rounded-[4px] bg-sunk p-3 font-mono text-[12.5px] leading-[1.5] whitespace-pre-wrap break-all text-ink">{prettyBody(sample.body, cs?.format ?? null)}</pre>
          : <Empty>No body.</Empty>}
      </section>
    </>
  )
}

function CodeTab({ atlas, st, con }: { atlas: Atlas; st: Station; con?: Connector }) {
  const loaded = useDetail(con?.id)
  const cs = con?.stations[st.id]
  const b = atlas.build
  const rows: { k: string; src: Src; ev: Evidence }[] = []
  if (cs?.src) rows.push({ k: 'Flow impl', src: cs.src, ev: cs.ev })
  if (con?.auth_src) rows.push({ k: 'Auth header', src: con.auth_src, ev: 'declared' })
  if (con) rows.push({ k: 'Connector', src: con.src, ev: 'declared' })
  for (const f of loaded?.detail?.dir_files ?? []) if (f !== con?.src.file) rows.push({ k: 'Connector file', src: { file: f, line: 1 }, ev: 'declared' })
  rows.push({ k: 'Request message', src: st.request_src, ev: st.ev }, { k: 'RPC', src: st.src, ev: st.ev })
  return (
    <>
      {con && !cs?.src && <p className="mb-3 text-sm text-ink-2">{con.name} has no flow implementation for {st.label} in source.</p>}
      <Section title="Where the code is">
        {rows.map((r, i) => <Fact key={i} k={r.k} ev={r.ev}><CodeRef src={r.src} build={b} /></Fact>)}
      </Section>
      <p className="text-[12.5px] text-muted">GitHub links pin commit <span className="font-mono">{b.short}</span>; VS Code opens your local checkout.</p>
    </>
  )
}

function TestsTab({ st, con, type }: { st: Station; con?: Connector; type?: PaymentType }) {
  const suite = st.tests.suite
  return (
    <>
      <Section title="Regression suite">
        <Fact k="Suite" ev={suite ? 'tested' : undefined}>{suite ? <Mono>{suite}</Mono> : 'none for this call'}</Fact>
        {suite && con && (
          <Fact k={con.name} ev="declared">
            {con.supported_suites.includes(suite) ? 'runs this suite' : 'does not list this suite in its spec'}
          </Fact>
        )}
      </Section>
      {st.tests.scenarios.length > 0 && (
        <section className="mb-5">
          <h3 className="mb-1.5 font-condensed text-[13px] font-semibold text-ink">{st.tests.scenarios.length} scenarios <Ev ev="tested" /></h3>
          <ul className="columns-2 gap-4 font-mono text-[12.5px] text-ink-2">
            {st.tests.scenarios.map(s => <li key={s} className="break-all">{s}</li>)}
          </ul>
        </section>
      )}
      {type && (
        <Section title={`${type.name}, verified by`}>
          {type.verified_by.regression.map(r => <Fact key={r} k="Regression" ev="tested"><Mono>{r}</Mono></Fact>)}
          {type.verified_by.e2e.map(e => (
            <Fact key={e} k={e.startsWith('planned:') ? 'E2E, planned' : 'E2E'} ev={e.startsWith('planned:') ? 'inferred' : 'tested'}>
              <Mono>{e.replace(/^planned:/, '')}</Mono>
            </Fact>
          ))}
          {!type.verified_by.regression.length && !type.verified_by.e2e.length && <Fact k="Tests">none yet</Fact>}
        </Section>
      )}
    </>
  )
}
