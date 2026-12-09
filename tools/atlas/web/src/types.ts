// Schema 1 of public/data/atlas.json and public/data/connectors/<id>.json, as tools/atlas/model.py writes them.

export type SupportState = 'works' | 'same' | 'no' | 'unknown'
/** Provenance: ran the code (field-probe), declared in source, covered by regression tests, or inferred. */
export type Ev = 'ran' | 'declared' | 'tested' | 'inferred'
export type Env = 'development' | 'sandbox' | 'production'
export type FamilyId = 'one_time' | 'mandate_setup' | 'recurring' | 'capture' | 'authentication' | 'wallet' | 'discovered'
export type PhaseId = 'sign_in' | 'client' | 'setup' | 'authenticate' | 'pay' | 'adjust' | 'follow_up' | 'events' | 'other'
export type Format = 'json' | 'form' | 'xml' | 'multipart' | 'other' | 'none'
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json }

/** A repo-relative source line (1-based). */
export interface Src {
  file: string
  line: number
}

export interface Build {
  commit: string
  short: string
  branch: string
  built_at: string // ISO 8601
  dirty: boolean
  behind: number | null // commits behind origin/main; null when origin/main could not be read
  ahead: number | null
  repo_url: string
}

export interface Phase {
  id: PhaseId
  label: string
}

/** One prism RPC. Phase "other" stations are not drawn on the metro; they are still knowledge-graph nodes. */
export interface Station {
  id: string // "Service.Rpc", e.g. "PaymentService.Authorize"
  label: string
  phase: PhaseId
  flow_key: string // field-probe flow key
  marker: string | null // connector macro flow marker; null for markerless stations (TokenAuthorize, ParseEvent…)
  aliases: string[]
  request: string // proto request message
  response: string
  description: string
  ev: Ev
  src: Src // the rpc line in services.proto
  request_src: Src // the request message line
  tests: { suite: string | null; scenarios: string[] } // regression suite "Service/Rpc"
}

export interface SideStep {
  id: string // wallet_sheet | challenge_3ds | redirect | external_3ds
  label: string
}

export interface Family {
  id: FamilyId
  label: string
}

export interface TypeStep {
  station: string
  optional?: true // dropped from a connector's type_steps when that connector doesn't implement it
}

/** A named payment type: one metro line. */
export interface PaymentType {
  id: string
  name: string
  family: FamilyId
  steps: TypeStep[]
  side_steps: string[] // SideStep ids: where the line rises into the customer's-device band
  pms: string[] // payment methods it applies to; the first is its default
  base: string | null // the type this one is a variant of
  guest: boolean // no customer, so no CustomerService.Create pre-step
  signal: {
    identifiers: string[] // fields that make it differ from base; [] when it doesn't
    station: string
    missing: 'same' | 'no' // the state when connector code reads none of the identifiers
  }
  derived_from: string | null // regression scenario "Service/Rpc/scenario" the patch comes from
  patch: Record<string, Json> // JSON merge-patch over the suite's default request
  patch_station: string
  verified_by: { regression: string[]; e2e: string[] } // e2e ids may start with "planned:"
  note: string
  named: true
  ev: Ev
}

/** A payment-shaping signal in proto that no named type covers: drawn as a dashed grey line. */
export interface Discovered {
  id: string // "enum:CaptureMethod.MANUAL_MULTIPLE", "flag:…", "rpc:…"
  label: string
  kind: 'enum' | 'flag' | 'rpc'
  station: string
  src: Src
  ev: Ev
}

export interface PmFamily {
  id: string
  label: string
  pms: { id: string; label: string }[]
}

export type AuthScheme = 'basic' | 'bearer' | 'oauth' | 'api_key_header' | 'multi_header' | 'signed' | 'body' | 'query' | 'unknown'

export interface Auth {
  scheme: AuthScheme
  header: string | null // header name(s); null for body / query / unknown
  template: string | null // e.g. "Authorization: Basic base64({api_key}:{api_secret})"; header schemes put
  // {credential} where each fake credential sat and join several headers with " · "
  ev: Ev
  evidence: string // what in the probe sample the inference matched
}

export type StationStatus = 'implemented' | 'stub' | 'unsupported' | 'unknown'
export type ProbeStatus = 'supported' | 'not_implemented' | 'not_supported' | 'error'

/** One connector at one station. */
export interface ConnectorStation {
  status: StationStatus
  reason: string // why it is stub / unsupported / unknown; "" when implemented; can run to ~560 chars
  ev: Ev
  src: Src | null
  http_method: string | null // "POST", "GET", …
  format: Format | null
  probe: ProbeStatus | null // the probe's "default" entry; null for pm-aware flows (Authorize, Tokenize)
  pms: Record<string, ProbeStatus> | null // pm-aware flows only: the probe status per payment method
  probe_gaps: string[] | null // pm-aware flows only: refusals the probe can't judge. Show "?", never "✕".
  // The model's state here (model.station_state, the same rule the roll-up reads). Views show these, never re-derive.
  state: SupportState | null // non-pm stations; null for pm-aware ones
  pm_states: Record<string, SupportState> | null // pm-aware stations: per probed pm
}

export interface Reason {
  text: string // "" for works
  station: string | null // failing station (no), signal station (same), first unconfirmed step (unknown)
  ev: Ev // what decided this cell: ran (probe steps alone), declared (a signal reference), inferred (a convergence)
  src: Src | null // the code line that decided it, when one did
}

export interface Connector {
  id: string
  name: string
  kind: 'payment' | 'authenticator'
  authenticator: boolean // true: no payment-type roll-up, so support / reasons / type_steps are {}
  src: Src
  auth: Auth
  auth_src: Src | null
  formats: Format[]
  base_urls: Partial<Record<Env, Record<string, string>>> // {env: {base_url, secondary_base_url…}}; may hold {{…}}
  base_url_srcs: Partial<Record<Env, Record<string, Src>>>
  credentials: string[] | null // ConnectorSpecificConfig fields; null when no config variant joins
  pre_steps: string[] // stations run before every type's steps
  pre_steps_conditional: string[] // stations run only sometimes: drawn dashed, not in the roll-up
  pre_steps_src: Record<string, Src>
  webhooks: Record<string, boolean> // IncomingWebhook fns the connector implements
  webhooks_src: Record<string, Src>
  supported_suites: string[] // regression suites "Service/Rpc" its spec lists
  stations: Record<string, ConnectorStation>
  // does its code read each signal identifier; refused: every code reference only returns a not-supported error
  signals: Record<string, { read: boolean; refused: boolean; ev: Ev; src: Src | null }>
  support: Record<string, Record<string, SupportState>> // type id -> pm -> state
  reasons: Record<string, Record<string, Reason>> // type id -> pm -> why
  type_steps: Record<string, string[]> // type id -> its stations for this connector (pre-steps + steps)
  summary: Record<SupportState, number> // named types, each counted at its first pm
}

export type WarningKind =
  | 'impl_probe_error'
  | 'probe_without_impl'
  | 'probe_disagrees'
  | 'format_mismatch'
  | 'unjoined_name'
  | 'unmapped_marker'
  | 'unmapped_probe_flow'
  | 'unprobed_authenticator'
  | 'unprobed_connector'

export interface Warning {
  kind: WarningKind
  connector: string | null
  station: string | null
  detail: string
}

export interface Atlas {
  schema: 1
  build: Build
  phases: Phase[]
  stations: Station[]
  side_steps: SideStep[]
  families: Family[]
  payment_types: PaymentType[]
  discovered: Discovered[]
  pm_families: PmFamily[]
  connectors: Connector[]
  warnings: Warning[]
}

/** One probe run of a station for one payment method ("default" for flows the probe runs once). */
export interface Sample {
  url: string | null
  method: string | null // as the probe writes it: "Post", "Get"…
  headers: Record<string, string> | null
  body: string | null
  proto_request: Record<string, Json> | null
  error: string | null // set when the probe produced no request
}

/** public/data/connectors/<id>.json */
export interface Detail {
  samples: Record<string, Record<string, Sample>> // station -> pm or "default" -> sample
  dir_files: string[]
}
