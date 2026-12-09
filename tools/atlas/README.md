# Prism Atlas

A local map of what every Prism connector can do, built straight from this repo.

Atlas answers questions like:

- Can connector X take payment type Y (say, a repeat CIT on a saved card) with payment method Z?
- If not, which step fails, and why?
- What exact HTTP request does Prism send to the connector for this step: method, URL, headers, body?
- How does the connector authenticate (bearer, basic, OAuth, signed, API-key header…), and what wire format does it
  speak (JSON, form, XML)?
- Which source file and line say so?

Each answer links back to the code it came from and carries a badge saying how sure it is.

## Run it

From the repo root:

```
make atlas                 # probe → build data → check → build web app → serve
make atlas SKIP_PROBE=1    # reuse this tree's cached probe run when a complete one exists (much faster)
make atlas-data            # data only (probe → build → check), no web app or server
```

Then open **http://127.0.0.1:4317**. It only listens on localhost. Stop it with Ctrl-C.

The first run compiles and runs `field-probe`, which takes a while. Probe output goes to `tools/atlas/.cache/probe/<commit>`
(git-ignored), never to the tracked `data/field_probe/`. The cache key is HEAD plus a hash of any uncommitted changes to
tracked files, so edits you haven't committed get a fresh probe run. New untracked files don't change the key. A run
is reused only when it finished (`.complete` marker); a killed or failed run is probed again.

You need Python 3, Node/npm, and the Rust toolchain plus `protoc`, the same setup as `make docs`.

The underlying commands, if you want them one at a time:

```
python3 tools/atlas/atlas.py build [--skip-probe]   # writes tools/atlas/web/public/data/
python3 tools/atlas/atlas.py check                  # invariants and golden facts; prints "check: OK"
npm --prefix tools/atlas/web ci && npm --prefix tools/atlas/web run build
python3 tools/atlas/atlas.py serve [--port 4317]
```

## What you see

- **Metro.** Each named payment type is a line. Its stations are the gRPC calls (Prism RPCs) it goes through,
  arranged by phase: Sign-in, Client, Setup, Authenticate, Pay, Adjust, Follow-up, Events. A "Found in code" group
  lists payment types the builder found in code that no named type covers yet. Click a station or a mark to open the
  inspector.
- **Inspector.** One station for the selected connector: status, reason, source link, and the Request tab with the
  exact outgoing request field-probe captured.
- **Coverage.** Connectors × payment types as a grid of the four states below, with totals.
- **Connector card.** One connector's auth scheme, wire formats, base URLs per environment, credentials config,
  pre-steps, webhooks, and its support for every payment type.
- **Explore.** A knowledge graph of stations, payment types, auth schemes, wire formats, payment-method families and
  connectors. Search for a node, tap it, and everything unrelated fades out.

The top bar shows the commit the map was built from. It also shows a chip when the map may be stale: "N behind main",
or "freshness unknown" when `origin/main` couldn't be fetched at build time. "dirty" includes untracked files.

## The four states

| Mark | Meaning |
|---|---|
| ● | **Works.** Every step is implemented and the probe built a request for each, and the connector code names one of the type's signal identifiers outside comments and strings (a name match, not a trace; Plan 2 traces it). A type with no identifiers (guest-*, wallets, cit-zero-auto, mit-mandate-id) rests on the probe alone. |
| ◑ | **Works, but sends the same request as the base type.** Every step runs, but the connector never reads the field that sets this type apart (for example `is_stored_credential` for repeat CIT), so the connector sees the same request it would for the simpler base type. The reason says which field. |
| ✕ | **Not supported.** A step is a stub or declared unsupported in the connector source, the probe refused this payment method there, or every code reference to the type's field is an explicit refusal. The reason names the step or the refusal. A field the code merely never names is ◑ or ?, never ✕. |
| ? | **Unknown.** The probe couldn't confirm every step, for example because it errored or produced no request. **"?" never means "no".** It means "not proven either way": check the reason and the source link. |

## Evidence badges

Every fact carries one `ev` badge, strongest first. A support cell's badge says what decided that cell: `ran` (the
probe steps alone), `declared` (a signal reference, linked to its line) or `inferred` (a convergence with the base type).

| Badge | Meaning |
|---|---|
| `ran` | Observed by running the code: field-probe executed the connector's transformer and captured the request (or its error). |
| `tested` | Backed by a regression test scenario. A named payment type derived from a regression scenario is `tested`. |
| `declared` | Read from source: a flow macro, a status list, a proto, a config file, an identifier the connector code references. True as written, but not executed. |
| `inferred` | Worked out by a rule, not read directly. Examples: the auth scheme guessed from where the probe's fake credentials land, or a hand-written payment type. Use the source link to check it. |

## Where each fact comes from

| Fact | Source | Badge |
|---|---|---|
| Stations (RPCs), their request/response messages, descriptions | `crates/types-traits/grpc-api-types/proto/` (`services.proto` and friends) | declared |
| Connector list and kind (payment / authenticator) | `crates/integrations/connector-integration/src/connectors/*.rs`, `authenticator_connectors/*.rs` | declared |
| Station status: implemented / stub / unsupported, with reason | the connector's flow macros, manual `ConnectorIntegrationV2` impls and `not_implemented` / `not_supported` lists, confirmed or overridden by field-probe | declared / ran |
| Per payment-method support at a station | field-probe status per payment method | ran |
| HTTP method of a station | the connector's flow macro (`http_method:`) | declared |
| Exact outgoing request (method, URL, headers, body) | field-probe sample (run into `tools/atlas/.cache/probe/`) | ran |
| Auth scheme and header template | inferred from where the probe's fake credentials land in the request, plus the connector's access-token hook | inferred |
| Wire format (json / form / xml / multipart) | the probe request's `Content-Type`, plus the format the flow macro declares (`curl_request: Json(…)`, `FormUrlEncoded(…)`…); a disagreement is a `format_mismatch` warning | declared |
| Base URLs per environment | `config/development.toml`, `config/sandbox.toml`, `config/production.toml` | declared |
| Credential fields | the connector's `*Config` message in `ConnectorSpecificConfig` (protos) | declared |
| Pre-steps (access token, customer create, tokenize…) | the connector's `ValidationTrait` hooks | declared |
| Webhooks | the connector's `impl IncomingWebhook` | declared |
| Signals: does the connector read `is_stored_credential`, `customer_id`, …? | identifier references in the connector's non-test source files, comments and string literals excluded | declared |
| Named payment types and their steps | `tools/atlas/catalog.json` | tested / inferred |
| A type's request difference from its base | diff of regression scenarios in `tests/regression/src/global_suites/`, or the catalog's explicit `patch` | tested / inferred |
| Supported test suites | `tests/regression/src/connector_specs/<connector>/specs.json` | declared |
| e2e scenario ids | `tests/e2e/scenarios/` | declared |
| "Found in code" types | optional proto fields and enums that shape a payment, plus e2e scenarios, that no named type uses yet | declared |
| Warnings (source and probe disagree, unmapped names…) | the builder, when two sources disagree | n/a |

## Add or rename a payment type

Payment types live in `tools/atlas/catalog.json`. To add one, copy a similar entry and set:

- `id`, `name`, `family` (`one_time`, `mandate_setup`, `recurring`, `capture`, `authentication`, `wallet`)
- `steps`: the stations it goes through, as proto `Service.Rpc` ids
- `pms`: the payment methods it applies to
- `base`: the simpler type it builds on, or `null`
- `signal.identifiers`: the fields that make it different. If the connector reads none of them, the type is ◑
  (`missing: "same"`) or ? (`missing: "unknown"`, for a variant the probe never runs). A name miss is never ✕.
  Leave it `[]` when the probe's base request already is this type (mit-mandate-id): the probe then decides. If every code reference to them is a refusal, the connector refuses the
  type: ✕ "connector refuses <field>". A refusal is an existence check (`.is_some()`, `if let Some(…)`) followed within
  4 lines by an `…Error::NotSupported` / `NotImplemented` (or a `not_supported(` / `not_implemented(` helper call), or
  a match arm naming the field that binds nothing (`X(_) =>`) and whose body, within 3 lines, is such an error.
- `derived_from`: a regression scenario (`Service/Rpc/scenario`) to derive the request patch from. Use an explicit
  `patch` instead when no scenario fits, and say so in `note`.
- `verified_by`: the regression and e2e scenarios that cover it.

To rename one, change `name` and keep `id` stable, because links and other types' `base` refer to the id. The build
validates the catalog and fails on a bad station, base or family. Run `make atlas-data SKIP_PROBE=1` to check your
change, then open a PR. A "Found in code" type is a good candidate for promotion to a named type.

## Known limits

- **Field tracing is not here yet (Plan 2).** Signals say whether connector code *references* a field (`declared`),
  not that the field changes the request. Plan 2 adds executed field tracing, request variants and a Fields tab.
- **Payouts and disputes are not lines.** Their RPCs are stations in the data and the inspector, but no payment
  type runs through them, so they never get a ● ◑ ✕ ?. Payout, FRM and surcharge connectors are not scanned.
- **Authenticators are excluded from coverage.** field-probe only iterates payment connectors, so authenticator
  connectors (e.g. netcetera) show source-declared station facts only, with an `unprobed_authenticator` warning.
- Probe samples are normalized (dates, ids and digests become placeholders) and signed with fake credentials, so a
  request shows the shape, not a real call.
- Auth scheme is `inferred` from one sample. When it reads `unknown`, the probe found no credential in headers, body or
  query. Header schemes list every header carrying a fake credential, with `{credential}` in its place
  (`multi_header` when there are several). The probe's fake values are normalized, so which credential goes in which
  header (username, password, merchant id…) is not known; check `get_auth_header`.
