import { useEffect, useState, type ReactNode } from 'react'
import { loadAtlas } from './data'
import { useSelection } from './state'
import { colorFor, dashFor } from './theme'
import type { Atlas, Ev as Evidence, SupportState } from './types'
import { EV_LABEL, Ev } from './ui/Ev'
import { STATE_LABEL, StateGlyph } from './ui/StateGlyph'
import { TopBar } from './ui/TopBar'

export default function App() {
  const [atlas, setAtlas] = useState<Atlas>()
  const [error, setError] = useState<string>()
  useEffect(() => {
    loadAtlas().then(setAtlas, (e: unknown) => setError(e instanceof Error ? e.message : String(e)))
  }, [])

  if (error) {
    return (
      <Notice title="The map data didn't load">
        {error}. Build it with <code className="font-mono text-ink">python3 tools/atlas/atlas.py build</code>, then reload.
      </Notice>
    )
  }
  if (!atlas) return <Notice title="Loading the map…" />
  return <Shell atlas={atlas} />
}

function Shell({ atlas }: { atlas: Atlas }) {
  const { view, station } = useSelection()
  return (
    <div className="flex h-dvh flex-col">
      <TopBar atlas={atlas} />
      <div className="flex min-h-0 flex-1">
        <main className="min-w-0 flex-1 overflow-auto">
          <div role="tabpanel" id="view-panel" aria-labelledby={`tab-${view}`}>
            {view === 'metro' && <Key atlas={atlas} />}
            {view === 'coverage' && <Notice title="Coverage">Payment types by connector, with counts, land here.</Notice>}
            {view === 'explore' && <Notice title="Explore">The knowledge graph of calls, types and connectors lands here.</Notice>}
          </div>
        </main>
        {station && <Inspector atlas={atlas} station={station} />}
      </div>
    </div>
  )
}

function Notice({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="max-w-xl px-6 py-8">
      <h2 className="text-lg font-semibold">{title}</h2>
      {children && <p className="mt-1 text-sm text-ink-2">{children}</p>}
    </div>
  )
}

// Stands in for the metro until it is built: the key a transit map carries.
function Key({ atlas }: { atlas: Atlas }) {
  return (
    <div className="px-6 py-6">
      <h2 className="text-base font-semibold">Lines</h2>
      <p className="mt-0.5 text-sm text-ink-2">Every payment type is a line. Lines in one family share a colour.</p>
      <div className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-x-10 gap-y-6">
        {atlas.families.map(f => {
          const lines = f.id === 'discovered'
            ? atlas.discovered.map(d => ({ id: d.id, name: d.label }))
            : atlas.payment_types.filter(t => t.family === f.id)
          return (
            <section key={f.id} aria-label={f.label}>
              <h3 className="font-condensed text-sm font-semibold text-ink-2">{f.label}</h3>
              <ul className="mt-1.5 space-y-1">
                {lines.map((t, i) => (
                  <li key={t.id} className="flex items-center gap-2.5 text-sm">
                    <svg width="28" height="8" aria-hidden="true" className="shrink-0">
                      <line x1="2" y1="4" x2="26" y2="4" strokeWidth="4" strokeLinecap="round"
                        style={{ stroke: colorFor({ family: f.id }, i) }} strokeDasharray={dashFor({ family: f.id })} />
                    </svg>
                    {t.name}
                  </li>
                ))}
              </ul>
            </section>
          )
        })}
      </div>
      <div className="mt-8 flex flex-wrap gap-x-16 gap-y-6">
        <section aria-label="Support">
          <h2 className="text-base font-semibold">Support</h2>
          <ul className="mt-2 space-y-1.5 text-sm">
            {(Object.keys(STATE_LABEL) as SupportState[]).map(s => (
              <li key={s} className="flex items-center gap-2"><StateGlyph state={s} />{STATE_LABEL[s]}</li>
            ))}
          </ul>
        </section>
        <section aria-label="Evidence">
          <h2 className="text-base font-semibold">Evidence</h2>
          <ul className="mt-2 space-y-1.5 text-sm">
            {(Object.keys(EV_LABEL) as Evidence[]).map(e => (
              <li key={e} className="flex items-center gap-2"><Ev ev={e} />{EV_LABEL[e]}</li>
            ))}
          </ul>
        </section>
      </div>
    </div>
  )
}

// Stands in for the step inspector: the drawer opens when a view selects a station.
function Inspector({ atlas, station }: { atlas: Atlas; station: string }) {
  const { set } = useSelection()
  const st = atlas.stations.find(s => s.id === station)
  return (
    <aside aria-label="Inspector" onKeyDown={e => { if (e.key === 'Escape') set({ station: undefined }) }}
      className="w-[26rem] max-w-full shrink-0 overflow-auto border-l border-rule px-5 py-4">
      <div className="flex items-baseline justify-between gap-4">
        <h2 className="text-lg font-semibold">{st?.label ?? station}</h2>
        <button type="button" onClick={() => set({ station: undefined })} className="text-sm text-ink-2 hover:text-ink">
          Close
        </button>
      </div>
      <p className="font-mono text-xs text-muted">{station}</p>
      {st && <p className="mt-3 text-sm text-ink-2">{st.description}</p>}
    </aside>
  )
}
