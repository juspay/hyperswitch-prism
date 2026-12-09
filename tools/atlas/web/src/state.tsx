import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react'
import type { Env } from './types'

export type View = 'metro' | 'coverage' | 'explore'

/** What every view shows: one shared selection. Unset connector = all connectors. */
export interface Selection {
  connector?: string
  pm: string
  typeId?: string
  station?: string
  env: Env
  view: View
}

export interface SelectionApi extends Selection {
  /** Merge a patch into the selection; pass a key as undefined to clear it. */
  set(patch: Partial<Selection>): void
}

const SelectionContext = createContext<SelectionApi | null>(null)

export function SelectionProvider({ children }: { children: ReactNode }) {
  const [selection, setSelection] = useState<Selection>({ pm: 'Card', env: 'sandbox', view: 'metro' })
  const set = useCallback((patch: Partial<Selection>) => setSelection(s => ({ ...s, ...patch })), [])
  const value = useMemo(() => ({ ...selection, set }), [selection, set])
  return <SelectionContext value={value}>{children}</SelectionContext>
}

export function useSelection(): SelectionApi {
  const selection = useContext(SelectionContext)
  if (!selection) throw new Error('useSelection() needs a <SelectionProvider> above it')
  return selection
}
