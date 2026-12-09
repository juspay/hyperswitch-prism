import { useMemo, useState, type ReactNode } from 'react'
import { useSelection, type View } from '../state'
import type { Atlas, Build, Connector, Env } from '../types'

const ALL = 'All connectors'
const VIEWS: { id: View; label: string }[] = [
  { id: 'metro', label: 'Metro' },
  { id: 'coverage', label: 'Coverage' },
  { id: 'explore', label: 'Explore' },
]
const ENVS: { id: Env; label: string }[] = [
  { id: 'development', label: 'Development' },
  { id: 'sandbox', label: 'Sandbox' },
  { id: 'production', label: 'Production' },
]
const CONTROL = 'h-8 rounded-[4px] border border-control bg-field px-2 text-sm text-ink'

export function TopBar({ atlas }: { atlas: Atlas }) {
  const { pm, env, set } = useSelection()
  return (
    <header className="flex flex-wrap items-end gap-x-8 gap-y-3 border-b border-rule px-5 pt-3 pb-2.5">
      <div className="flex items-center gap-2.5 self-center">
        <Mark />
        <div>
          <h1 className="text-xl leading-none font-semibold tracking-[-0.01em]">Prism Atlas</h1>
          <BuildStamp build={atlas.build} />
        </div>
      </div>
      <ViewTabs />
      <div className="ml-auto flex flex-wrap items-end gap-x-4 gap-y-2">
        <Field label="Connector" id="connector">
          <ConnectorPicker connectors={atlas.connectors} />
        </Field>
        <Field label="Payment method" id="pm">
          <select id="pm" value={pm} onChange={e => set({ pm: e.target.value })} className={`${CONTROL} w-44`}>
            {atlas.pm_families.map(f => (
              <optgroup key={f.id} label={f.label}>
                {f.pms.map(p => <option key={p.id} value={p.id}>{p.label}</option>)}
              </optgroup>
            ))}
          </select>
        </Field>
        <Field label="Environment" id="env">
          <select id="env" value={env} onChange={e => set({ env: e.target.value as Env })} className={`${CONTROL} w-36`}>
            {ENVS.map(e => <option key={e.id} value={e.id}>{e.label}</option>)}
          </select>
        </Field>
      </div>
    </header>
  )
}

/** Routes leaving a station: a prism splitting one call into coloured lines. */
function Mark() {
  return (
    <svg width="32" height="32" viewBox="0 0 32 32" aria-hidden="true" className="shrink-0">
      <g strokeWidth="3.5" strokeLinecap="round">
        <path d="M10 16 27 6" style={{ stroke: 'var(--line-one_time-2)' }} />
        <path d="M10 16h18" style={{ stroke: 'var(--line-mandate_setup-2)' }} />
        <path d="M10 16l17 10" style={{ stroke: 'var(--line-wallet-2)' }} />
      </g>
      <circle cx="10" cy="16" r="5.5" strokeWidth="3" style={{ fill: 'var(--surface)', stroke: 'var(--ink)' }} />
    </svg>
  )
}

function Field({ label, id, children }: { label: string; id: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="font-condensed text-xs font-medium text-muted">{label}</label>
      {children}
    </div>
  )
}

function ViewTabs() {
  const { view, set } = useSelection()
  const go = (i: number) => {
    const next = VIEWS[(i + VIEWS.length) % VIEWS.length].id
    set({ view: next })
    document.getElementById(`tab-${next}`)?.focus()
  }
  return (
    <div role="tablist" aria-label="View" className="flex gap-5 self-end">
      {VIEWS.map((v, i) => (
        <button key={v.id} id={`tab-${v.id}`} type="button" role="tab" aria-selected={view === v.id}
          aria-controls="view-panel" tabIndex={view === v.id ? 0 : -1} onClick={() => set({ view: v.id })}
          onKeyDown={e => {
            const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: VIEWS.length - 1 }[e.key]
            if (to !== undefined) { e.preventDefault(); go(to) }
          }}
          className="-mb-[11px] border-b-[3px] border-transparent pb-2 text-[15px] font-medium text-ink-2 hover:text-ink aria-selected:border-ink aria-selected:text-ink">
          {v.label}
        </button>
      ))}
    </div>
  )
}

/** Native combobox: type or pick a connector; empty means all connectors. Exact name or id selects. */
function ConnectorPicker({ connectors }: { connectors: Connector[] }) {
  const { connector, set } = useSelection()
  const [draft, setDraft] = useState<string | null>(null) // text being typed that names no connector yet
  const sorted = useMemo(() => [...connectors].sort((a, b) => a.name.localeCompare(b.name)), [connectors])
  const byText = useMemo(
    () => new Map(connectors.flatMap((c): [string, string][] => [[c.name.toLowerCase(), c.id], [c.id, c.id]])),
    [connectors],
  )
  const name = connectors.find(c => c.id === connector)?.name ?? ''

  const onType = (text: string) => {
    const key = text.trim().toLowerCase()
    const id = byText.get(key)
    if (id || key === '' || key === ALL.toLowerCase()) {
      set({ connector: id })
      setDraft(null)
    } else {
      setDraft(text)
    }
  }
  return (
    <>
      <input id="connector" type="search" list="connector-list" placeholder={ALL} autoComplete="off" spellCheck={false}
        value={draft ?? name} onChange={e => onType(e.target.value)} onBlur={() => setDraft(null)}
        className={`${CONTROL} w-52 placeholder:text-muted`} />
      <datalist id="connector-list">
        <option value={ALL} />
        {sorted.map(c => <option key={c.id} value={c.name} />)}
      </datalist>
    </>
  )
}

function when(iso: string): string {
  const d = new Date(iso)
  return Number.isNaN(d.getTime()) ? iso
    : d.toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
}

/** short sha · build time, plus a chip when the map may be stale (behind origin/main, or that couldn't be read). */
function BuildStamp({ build }: { build: Build }) {
  const about = [
    `${build.branch} at ${build.commit}${build.dirty ? ' with uncommitted changes' : ''}`,
    build.ahead ? `${build.ahead} commits ahead of origin/main` : '',
    `built ${build.built_at}`,
  ].filter(Boolean).join('; ')
  const stale = build.behind === null
    ? { text: 'freshness unknown', why: 'origin/main could not be read when this map was built, so it may be stale. Rebuild with network access to check.' }
    : build.behind > 0
      ? { text: `${build.behind} behind main`, why: `Built from a commit ${build.behind} behind origin/main. Merge main and rebuild to refresh the map.` }
      : null
  return (
    <div className="mt-1.5 flex items-center gap-2 text-xs leading-none text-muted">
      <p title={about}>
        <span className="font-mono">{build.short}</span> · <time dateTime={build.built_at}>{when(build.built_at)}</time>
      </p>
      {stale && (
        <p title={stale.why} className="rounded-[3px] bg-warn-bg px-1 py-0.5 font-medium text-warn-ink">
          <span aria-hidden="true">⚠ </span>{stale.text}
          <span className="sr-only">: {stale.why}</span>
        </p>
      )}
    </div>
  )
}
