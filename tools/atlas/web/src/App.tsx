import { useEffect, useState, type ReactNode } from 'react'
import { loadAtlas } from './data'
import { useSelection } from './state'
import { Inspector } from './inspector/Inspector'
import { Metro } from './metro/Metro'
import type { Atlas } from './types'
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
            {view === 'metro' && <Metro atlas={atlas} />}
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

