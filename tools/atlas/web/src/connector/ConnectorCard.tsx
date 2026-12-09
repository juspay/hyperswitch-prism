import { useMemo, type ReactNode } from 'react'
import { STATES, familyState, typePm } from '../coverage/coverage'
import { useSelection } from '../state'
import { typeColor } from '../theme'
import type { Atlas, Connector, SupportState } from '../types'
import { Ev } from '../ui/Ev'
import { STATE_LABEL, StateGlyph } from '../ui/StateGlyph'

const WEBHOOKS: { key: string; label: string }[] = [
  { key: 'process_payment_webhook', label: 'Payment events' },
  { key: 'process_refund_webhook', label: 'Refund events' },
  { key: 'process_dispute_webhook', label: 'Dispute events' },
  { key: 'verify_webhook_source', label: 'Verifies source' },
]

/** The whole connector at a glance, above the metro. */
export function ConnectorCard({ atlas, connector }: { atlas: Atlas; connector: Connector }) {
  const { env, pm, typeId, set } = useSelection()
  const c = connector
  const stationLabel = useMemo(() => new Map(atlas.stations.map(s => [s.id, s.label])), [atlas])
  const pmLabel = useMemo(() => new Map(atlas.pm_families.flatMap(f => f.pms.map(p => [p.id, p.label] as const))), [atlas])
  const urls = Object.entries(c.base_urls[env] ?? {})
  const signals = Object.entries(c.signals)
  const implemented = Object.entries(c.stations).filter(([, s]) => s.status === 'implemented').map(([id]) => id)
  const named = (id: string) => stationLabel.get(id) ?? id

  return (
    <section aria-label={`${c.name} connector`} className="mx-5 mt-4 rounded-[6px] border border-rule bg-field">
      <header className="flex flex-wrap items-baseline gap-x-5 gap-y-2 border-b border-rule px-4 py-3">
        <h2 className="text-xl leading-tight font-semibold">{c.name}</h2>
        <span className="font-mono text-[13px] text-muted">{c.id}</span>
        {c.authenticator ? (
          <p className="text-sm text-ink-2">Authenticator: it runs a step for payment connectors, so it has no payment types of its own.</p>
        ) : (
          <p className="flex flex-wrap items-center gap-x-3 text-sm text-ink-2"
            aria-label={`${atlas.payment_types.length} payment types: ${STATES.map(s => `${c.summary[s]} ${STATE_LABEL[s]}`).join(', ')}`}>
            {STATES.map(s => (
              <span key={s} title={STATE_LABEL[s]} className="flex items-center gap-1">
                <StateGlyph state={s} size={13} /><span className="tabular-nums text-ink">{c.summary[s]}</span>
              </span>
            ))}
            <span className="text-muted">of {atlas.payment_types.length} payment types, each at its first method</span>
          </p>
        )}
      </header>

      <dl className="grid grid-cols-[repeat(auto-fit,minmax(17rem,1fr))] gap-x-8 gap-y-3 px-4 py-3 text-sm">
        <Fact k="Sign-in">
          <span className="flex flex-wrap items-center gap-2">
            {c.auth.template ? <code className="font-mono text-[13px] break-all">{c.auth.template}</code>
              : <span className="text-ink-2">{c.auth.scheme.replace(/_/g, ' ')}</span>}
            <Ev ev={c.auth.ev} />
          </span>
        </Fact>
        <Fact k="Credentials">
          {c.credentials === null ? <span className="text-ink-2">no proto config (legacy headers)</span>
            : c.credentials.length === 0 ? <span className="text-ink-2">none</span>
              : <Chips items={c.credentials.map(x => ({ key: x, body: <code className="font-mono text-[12.5px]">{x}</code> }))} />}
        </Fact>
        <Fact k={`Base URL, ${env}`}>
          {urls.length === 0 ? <span className="text-ink-2">none in {env} config</span> : urls.map(([k, u]) => (
            <span key={k} className="block">
              {urls.length > 1 && <span className="mr-1.5 text-muted">{k.replace(/_/g, ' ')}</span>}
              <code className="font-mono text-[12.5px] break-all">{u}</code>
              {u.includes('{{') && <span className="ml-1.5 text-[12px] text-muted" title="The {{…}} part comes from the merchant's account">templated</span>}
            </span>
          ))}
        </Fact>
        <Fact k="Request format">
          {c.formats.length ? c.formats.join(', ') : <span className="text-ink-2">unknown</span>}
        </Fact>
        {!c.authenticator && (
          <Fact k="Runs first">
            {c.pre_steps.length + c.pre_steps_conditional.length === 0 ? <span className="text-ink-2">nothing</span> : (
              <Chips items={[
                ...c.pre_steps.map(s => ({ key: s, body: named(s), title: `${named(s)}: runs before every payment type` })),
                ...c.pre_steps_conditional.map(s => ({ key: s, body: named(s), dashed: true, title: `${named(s)}: runs only sometimes` })),
              ]} />
            )}
          </Fact>
        )}
        {!c.authenticator && (
          <Fact k="Webhooks">
            <Chips items={WEBHOOKS.map(w => ({
              key: w.key, title: `${w.label}: ${c.webhooks[w.key] ? 'implemented' : 'not implemented'} (${w.key})`,
              body: <span className="flex items-center gap-1"><StateGlyph state={c.webhooks[w.key] ? 'works' : 'no'} size={11} />{w.label}</span>,
            }))} />
          </Fact>
        )}
        {signals.length > 0 && (
          <Fact k="Payment signals">
            <details>
              <summary className="cursor-pointer text-ink">
                Reads {signals.filter(([, s]) => s.read).length} of {signals.length}
              </summary>
              <ul className="mt-1.5 flex flex-wrap gap-1.5">
                {signals.map(([id, s]) => (
                  <li key={id} title={`${id}: ${s.read ? 'read' : s.refused ? 'refused (not-supported error)' : 'not read'} by its code`}
                    className="flex items-center gap-1 rounded-[3px] bg-sunk px-1.5 font-mono text-[12px]">
                    <StateGlyph state={s.read ? 'works' : 'no'} size={10} />{id}
                  </li>
                ))}
              </ul>
            </details>
          </Fact>
        )}
        {c.authenticator && (
          <Fact k="Calls it implements">
            {implemented.length ? <Chips items={implemented.map(s => ({ key: s, body: named(s) }))} /> : <span className="text-ink-2">none</span>}
          </Fact>
        )}
      </dl>

      {!c.authenticator && (
        <div className="flex flex-wrap gap-x-10 gap-y-3 border-t border-rule px-4 py-3">
          <TypeGrid atlas={atlas} c={c} pm={pm} typeId={typeId} pmLabel={pmLabel}
            pick={id => set({ typeId: typeId === id ? undefined : id, station: undefined })} />
          <div className="min-w-0 flex-1">
            <h3 className="font-condensed text-[13px] font-semibold text-ink">Payment methods at Authorize</h3>
            <ul className="mt-1.5 flex flex-wrap gap-1.5">
              {atlas.pm_families.map(f => {
                const s = familyState(c, f)
                return (
                  <li key={f.id} title={`${f.label}: ${s === 'works' ? 'works for at least one method' : STATE_LABEL[s]}`}
                    className={`flex items-center gap-1 rounded-[3px] border px-1.5 py-0.5 text-[13px] ${
                      s === 'works' ? 'border-control text-ink' : 'border-rule text-muted'}`}>
                    <StateGlyph state={s} size={11} />{f.label}
                  </li>
                )
              })}
            </ul>
          </div>
        </div>
      )}
    </section>
  )
}

/** Payment types × their methods: one column per type, one row per method any type applies to. */
function TypeGrid({ atlas, c, pm, typeId, pmLabel, pick }: {
  atlas: Atlas
  c: Connector
  pm: string
  typeId?: string
  pmLabel: Map<string, string>
  pick: (id: string) => void
}) {
  const types = atlas.payment_types
  const pms = [...new Set(types.flatMap(t => t.pms))]
  return (
    <div>
      <h3 className="font-condensed text-[13px] font-semibold text-ink">Payment types by method</h3>
      <table className="mt-1.5 border-separate border-spacing-0 font-condensed text-[12px]">
        <thead>
          <tr>
            <th />
            {types.map(t => (
              <th key={t.id} scope="col" title={t.name} className="px-px pb-1">
                <span className="sr-only">{t.name}</span>
                <span aria-hidden="true" className="mx-auto block h-1 w-4 rounded-full" style={{ background: typeColor(atlas, t.id) }} />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {pms.map(p => (
            <tr key={p}>
              <th scope="row" className={`pr-2 text-left font-normal whitespace-nowrap ${p === pm ? 'font-semibold text-ink' : 'text-ink-2'}`}>
                {pmLabel.get(p) ?? p}
              </th>
              {types.map(t => {
                if (!t.pms.includes(p)) return <td key={t.id} />
                const state: SupportState = c.support[t.id]?.[p] ?? 'unknown'
                const reason = c.reasons[t.id]?.[p]?.text
                const label = `${t.name} with ${pmLabel.get(p) ?? p}: ${STATE_LABEL[state]}${reason ? `. ${reason}` : ''}`
                const shown = typePm(t, pm) === p // the method the metro judges this type with
                return (
                  <td key={t.id} className="p-0 text-center">
                    <button type="button" title={label} aria-label={label} aria-pressed={typeId === t.id && shown}
                      onClick={() => pick(t.id)}
                      className={`grid size-5 place-items-center rounded-[3px] hover:bg-sunk aria-pressed:bg-sunk aria-pressed:ring-1 aria-pressed:ring-ink ${shown ? '' : 'opacity-60'}`}>
                      <StateGlyph state={state} size={11} />
                    </button>
                  </td>
                )
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function Fact({ k, children }: { k: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="font-condensed text-[12.5px] text-muted">{k}</dt>
      <dd className="mt-0.5 text-ink">{children}</dd>
    </div>
  )
}

function Chips({ items }: { items: { key: string; body: ReactNode; title?: string; dashed?: boolean }[] }) {
  return (
    <ul className="flex flex-wrap gap-1.5">
      {items.map(i => (
        <li key={i.key} title={i.title}
          className={`rounded-[3px] border px-1.5 py-px text-[13px] ${i.dashed ? 'border-dashed border-control text-ink-2' : 'border-rule bg-sunk'}`}>
          {i.body}
        </li>
      ))}
    </ul>
  )
}
