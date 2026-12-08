# End-to-end tests

These tests exercise payment flows through Hyperswitch and UCS against processor sandbox environments.

## Quick start

After the one-time setup below, the minimal command starts the latest published HS nightly
and the default UCS image and opens Playwright UI for every configured connector:

```sh
npm run e2e
```

Append a connector name to focus the UI, or add `--headless` to run without UI:

```sh
npm run e2e -- adyen
npm run e2e -- adyen --headless
```

The runner configures HS → UCS routing only when it starts HS. With `--hs`, it
uses the selected HS as configured; that server must already route the tested
connector to UCS. All commands below still require the one-time setup and
`CONNECTOR_AUTH_FILE_PATH`.

| Target | Command | What the runner starts or configures |
| --- | --- | --- |
| Managed local images | `npm run e2e` | Starts HS, UCS and their dependencies; sets HS's UCS-only connector list from the discovered connector folders. |
| Developer's running UCS | `npm run e2e -- adyen --ucs http://localhost:8000` | Starts managed HS and dependencies; points HS to that UCS and sets the UCS-only connector list. |
| Already running local HS | `npm run e2e -- adyen --hs http://localhost:8080` | Starts no services; uses that HS's existing UCS routing and configuration. |
| Already running integ/sandbox HS | `npm run e2e -- adyen --hs https://sandbox-hs.example` | Starts no services; uses that HS's existing UCS routing and configuration. |

For either `--hs` command, supply `HS_ADMIN_API_KEY` through the environment
when the target requires it. The target must accept the current HS admin
header (`Authorization: admin-api-key=…`) and allow creation of disposable test
merchants. Do not use a production HS target.

### One-time setup

Requirements: Node.js 22+, Docker Compose 2.24.4+, and a Hyperswitch-compatible connector credentials JSON file. The Compose override uses the standard `!override` and `!reset` merge tags.

```sh
cd tests/e2e
npm ci
npx playwright install chromium
export CONNECTOR_AUTH_FILE_PATH=/absolute/path/to/connector-auth.json
```

Chromium is needed for browser journeys such as redirect-based 3DS. API-only
scenarios do not open a browser. The install downloads Playwright's compatible
Chromium build once; Firefox and WebKit are not needed for this suite.

The default command starts or reuses the isolated development stack and opens
Playwright UI with every connector project. Choose individual scenarios or
folders in the UI. Passing a registered connector name selects all of its
synthetic merchant variants. Stop the managed stack with `npm run stack:down`;
database volumes are retained.

### Optional targets and versions

For an existing HS target, configure its UCS endpoint and UCS-only connector
selection in that deployment before running the test. The runner does not edit
its TOML, environment, or Superposition settings. Keep environment URLs and
admin keys outside source control. Set
`HS_DATABASE_URL` only when read-only database verification is available;
otherwise API checks continue and unavailable DB evidence is annotated. A DB
query that returns an incorrect value still fails.

For UCS started by a connector developer with `cargo run`, the runner translates
its loopback address for the containerized HS. Testers can pass `localhost` as
shown above; no Docker-specific hostname is required. The managed E2E runner
uses HS port 8080 to match its advertised browser redirect URL. To use an
already running HS on a different port, pass its URL with `--hs`, for example
`npm run e2e -- stripe --hs http://localhost:8088`. The existing deployment's
advertised redirect URL must be reachable by the browser.

To select specific published images by tag:

```sh
npm run e2e -- adyen --hs-tag <tag> --ucs-tag <tag>
```

`HS_IMAGE` and `UCS_IMAGE` remain advanced full-image overrides. Do not combine
them with their corresponding tag options.

### Read and run tests in the UI

The left tree follows the scenario folders. Numbered payment operation folders put create and confirm ahead of capture and void in the default single-worker file order. Each journey can run by itself. Expand a spec-file row, then select
its human-readable test title; selecting the file itself shows TypeScript source
for developer debugging.

- Use the green play button beside a folder, file, or test to run that scope.
- Read **Annotations** for **What this test does**, **Pass criteria**, and any
  **Connector-specific behavior**, plus the target mode and available HS/UCS
  revisions.
- Read **Actions** for the ordered payment journey and its checks.
- Read **Attachments** for expected/actual comparisons and correlated,
  masked UCS evidence when available. Missing optional UCS or DB evidence should be annotated. A passing API call alone does not verify a connector call.

API-only tests leave the browser preview at `about:blank`. A processor page is
shown only by browser journeys such as redirect-based 3DS.

For a headless full-suite run, start the stack and use the ordinary Playwright
command:

```sh
npm run stack:up
npm test -- --project adyen/merchant_01
```

Open its HTML report with `npx playwright show-report`.

`HS_IMAGE` and `UCS_IMAGE` select container images. The managed stack pulls the published HS `nightly` tag on startup. It uses the resolved image digest for both source revision discovery and the router container, and records the original image reference and resolved digest in the report. The default UCS image, supporting service images, and gRPC health probe remain pinned. The versioned Diesel installer is checked against its recorded SHA-256 before execution; that installer also verifies the platform binary checksum. Configuration and migrations come from the matching Hyperswitch source revision, cached after the first run. `HS_SOURCE_DIR` can supply an existing matching checkout; `HS_REF` can explicitly select its revision. Use reviewed versions or digests for image overrides in Jenkins.

HS uses its supported `ROUTER__...` environment overrides; upstream TOML is unchanged. The UCS wrapper adds the standard gRPC health probe, and Compose starts HS after UCS is healthy. Redis is internal to the Compose network; PostgreSQL binds to loopback on `HS_DB_PORT` (default `15432`). `HS_PORT` overrides the published port when calling `stack:up` directly. The managed `npm run e2e` runner uses `8080` for browser redirects.

Stack startup discovers synthetic merchant definitions under `connectors/<connector>/merchant_XX.ts` and configures HS's `ucs_only_connectors` from their connector folders. Adding a merchant file therefore also selects UCS-only execution for its connector; there is no separate connector list or merchant rollout configuration. Restart the stack after changing merchant files. Playwright and stack startup use the same loader.

Merchant setup enables UCS before payment calls. Merchant, profile, API-key, connector-account, and routing administration remain HS operations. The scenario verifies the payment's recorded UCS gateway. Response metadata and database state describe the payment, so neither alone proves a fresh UCS PSync call. Proving an individual flow requires its correlated UCS events; the current scenario does not assert a fresh PSync call.

## Report

Each test shows **What this test does** and **Pass criteria** annotations,
ordered API steps, and expected/actual comparison attachments. Group one API
call and its assertions inside `report.step(...)`. It displays the call, the
checks, and then the correlated audit evidence, including when a check fails.
The scenario still owns every call and assertion.

After each payment or refund response, a separate collector matches its `x-request-id` against UCS's processed, masked event JSON. UCS logs this payload at INFO level regardless of Kafka being enabled. The collector accepts the dedicated `ucs_event` field when present, or the exact existing event-publisher message format from `ucs_common_utils::events`. It parses only the event JSON and never attaches the surrounding log record. Attachments are named by API call, flow, and stage (`GrpcRequest` or `ConnectorCall`) and contain the original masked event, including request/response data. Repeated calls are retained and ordered by event timestamp.

Keep UCS console logging enabled at INFO level with JSON log format, as configured by the local stack. `UCS_LOG_CONTAINER` can select the UCS container for a dedicated test stack; otherwise the collector selects the local Compose project's UCS service. Missing events or bounded Docker-log collection failures produce annotations, not empty event attachments. Collection is diagnostic and does not assert completeness or turn a stored-state retrieval into proof of PSync execution. Credentials and unmasked HS request/response bodies are never attached.

`UCS_ENVIRONMENT` selects the UCS service configuration: `development` (default) loads `development.toml`; `sandbox` loads `sandbox.toml`. Set it explicitly when starting a CI stack:

```sh
# Local default
npm run stack:up

# CI runtime configuration
UCS_ENVIRONMENT=sandbox npm run stack:up
```

There is no automatic Jenkins detection. `stack:up` accepts only `development` and `sandbox`, rejecting `production`. In both modes, merchant connector accounts use `test_mode: true` and sandbox credentials. Changing the service configuration does not change that payment-test setting or select a credentials source; CI downloads credentials separately as described below. The UCS build context is limited to `stack/`; its Dockerfile adds a health probe to the published image without compiling UCS.

For an existing dedicated test stack, set `HS_BASE_URL`, `HS_ADMIN_API_KEY`, and `HS_DATABASE_URL` as appropriate.

## Credentials

`CONNECTOR_AUTH_FILE_PATH` always points to a local, decrypted HS connector credentials JSON file, not UCS regression TOML. Local runs can export that variable or set it on the `npm test` command.

The loader uses the connector's `id` as the credentials key by default. Set the optional `credentialKey` only when the external file uses a different key. It accepts a direct entry such as `adyen.connector_account_details`, or a nested entry such as `adyen.connector_1.connector_account_details`. A single nested credential entry is selected automatically. If the connector has several entries, set `credentialEntry: "connector_1"` in its definition. Multiple entries are never selected by object ordering.

The credential entry's optional `metadata` is forwarded to the merchant connector account during setup. This is distinct from payment `metadata` or `connector_metadata` in a payment request. The account fields `additional_merchant_data` and `connector_webhook_details` are also forwarded when supplied in the external entry. Supply actual connector-required account data in that file; use request overrides only for justified payment-request differences. Absent or null optional account fields are omitted.

### CI preparation

CI should fetch and decrypt credentials before starting the test process. It then supplies the same local file path used by local runs. This keeps AWS access and decryption outside payment tests; a Jenkins pipeline can use this preparation without changing the framework.

Use disposable Jenkins agents with sandbox-only secrets, minimal permissions, and restricted network access. Do not give untrusted fork code access to credentials or the Docker daemon.

For Jenkins, provide an AWS identity with access to the encrypted object, `CONNECTOR_AUTH_S3_URI`, and either a secret file path in `CONNECTOR_AUTH_PASSPHRASE_FILE` or the `CONNECTOR_AUTH_PASSPHRASE` secret. If both are supplied, the file takes precedence. With AWS CLI and GnuPG available:

```sh
npm run test:s3
```

The command downloads and decrypts into a private temporary directory, runs `npm test` with `CONNECTOR_AUTH_FILE_PATH`, and removes the downloaded and decrypted files on exit, including test failures. It forwards test arguments, such as `npm run test:s3 -- --grep adyen`. The URI and passphrase come from Jenkins configuration, not this repository; no Jenkins pipeline is included. If Jenkins already provides a decrypted JSON secret file, set `CONNECTOR_AUTH_FILE_PATH` and run `npm test` directly. Do not include downloaded or decrypted files in test artifacts.

## Scenarios

Before payment calls, fixtures lazily provision one merchant environment for each
connector merchant variant in the Playwright worker. That environment contains the
merchant, one-hour API key, business profile, base sandbox connector account and
single-connector routing rule. Every journey in that project reuses it; customers,
payments, mandates, captures, refunds and void state remain isolated to the journey.
Setup validates the returned merchant association, profile, sandbox mode, and
enabled payment methods.

In Playwright UI, select a scenario and open **Actions**. Expand
**Prepare connector merchant variant** to see the mandatory prerequisite. The
first selected scenario expands into the complete provisioning sequence; later
scenarios reuse that project environment. A single selected scenario still works
without running a separate setup test first. Route activation is configuration.
The payment's recorded gateway and correlated events are checked or reported
separately after the call.

| Resource | Lifecycle scope |
| --- | --- |
| HS/UCS stack | Entire local run |
| Merchant, API key, business profile, base connector account and routing | Connector merchant variant project |
| Alternative connector account or configuration | Only the journey that requires it |
| Customer, payment, saved card, mandate, token, capture, refund and void state | Individual journey |

Each connector merchant variant declares its base connector-account configuration.
Card variants can reuse `cardCreditConnectorAccount`. Each scenario separately
declares the payment methods it requires, and setup fails if the base account does
not enable them. A materially different connector account belongs to the one
scenario needing it rather than changing the shared base account. Optional merchant
contact fields, webhook subscriptions, parent merchants, tokenization, and mandate
settings are not enabled implicitly. Customer creation belongs in a journey that
actually uses a customer.

The implemented Adyen scenario requires `succeeded` in the create/confirm response, the full amount received, and zero amount left capturable. It includes inline customer creation, full billing and shipping, browser information, description, metadata, a merchant order reference and order items. It checks their returned values, merchant/profile ownership, one attempt, a normalized return URL, null error/mandate fields, generated reference presence, then verifies the recorded charged attempt through UCS and existence of the associated customer record. Generated processor references are reported only as presence checks. It does not retrieve or synchronize the payment, accept `processing`, poll through intermediate states, or exercise failure scenarios.

Each shared test describes a complete merchant journey. Read the test top to bottom to see its requests, response checks, and optional evidence. A spec may group related cases that cover distinct behavior. Each case runs independently.

```ts
const payment = await report.step("Create and confirm payment", async () => {
  const response = await payments.createPayment("initial-payment", {
    profile_id: merchant.profileId,
    amount: 6000,
    currency: "USD",
    confirm: true,
    payment_method: "card",
    payment_method_data: { card: createCard(connector.card) },
  });
  await report.check("Confirmation", {
    actual: response.status,
    expected: "succeeded",
  }, ({ actual, expected }) => expect(actual).toBe(expected));
  return response;
});

await report.step("Verify recorded payment outcome", async () => {
  const recorded = await databaseEvidence.readPayment(payment.payment_id);
  await report.check("Recorded payment outcome", {
    actual: recorded,
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
```

Responses are ordinary objects. Any returned field can be passed to a later operation using normal TypeScript variables. Requests use HS API field names. Resource adapters apply configured connector request differences before sending; they do not duplicate the full HS API schema or add payment defaults. The shared adapters use the provisioned merchant's server API key.

Use native Playwright `expect` for equality, partial nested objects, arrays, ranges and other assertions. `report.check(name, { actual, expected }, assertion)` runs the supplied assertion and attaches those selected values even if it fails. It does not interpret matchers or define another assertion language. Mutating requests are never retried automatically.

Choose `toMatchObject` for partial nested objects and `toEqual` for exact object/array equality. A range can use `report.check("Amount received > 0", { actual: response.amount_received, expected: 0 }, ({ actual, expected }) => expect(actual).toBeGreaterThan(expected))`. Expected/actual values are explicitly selected for the report: do not attach entire payment responses, credentials or card data. Use boolean presence checks for sensitive references. The scenario still owns all matching logic.

The shared specs include six one-time No3DS journeys, browser-challenge 3DS,
frictionless 3DS, external 3DS, three connector-mandate variants, card-with-NTI recurring,
saved-card repeat CIT, full void, partial capture, overcapture, incremental
authorization, forced payment synchronization, full and partial refund, and
refund reversal, and signed payment webhook replay. Manual-capture journeys submit a full capture and assert its
response; Adyen reports manual capture asynchronously, so this suite does not
claim settlement before its completion webhook. Adyen explicitly excludes
PSync because its redirect-completion sync requires customer-returned encoded
data. Other connector exclusions document unsupported or not-yet-validated
behavior. Files ending in `.planned.ts` reserve agreed scenario names and
locations but are not executable tests or catalog entries. The comprehensive
automatic inline-confirmation sequence is:

### Coverage matrix

`✅` means an executable scenario passed against its owning sandbox connector in
this change. `🔵` means executable coverage has been added but not yet validated
against its owning sandbox connector. `🟡` means the agreed scenario has a `.planned.ts`
placeholder but is not executable coverage. `❌` means the scenario is not yet
represented; it does not mean that Adyen or HS cannot support it.

| Journey | Status | Current coverage |
| --- | :---: | --- |
| Guest payment, manual capture (without customer) | ✅ | Authorize without a customer, then fully capture |
| Guest payment, automatic capture (without customer) | ✅ | Inline confirm and automatic capture |
| One-time payment, manual capture | ✅ | Inline and separate confirmation variants, followed by full capture |
| One-time payment, automatic capture | ✅ | Inline and separate confirmation variants. |
| Checkout payment-method eligibility | 🔵 | The separate-confirmation journey checks whether the configured connector offers Visa credit before confirming. |
| Setup mandate, nonzero CIT, manual capture | ✅ | Setup → accepted full-capture request → connector-mandate recurring journey; Adyen capture completion is asynchronous |
| Setup mandate, nonzero CIT, automatic capture | ✅ | Nonzero setup followed by an off-session recurring charge |
| Setup mandate, zero CIT, manual capture | ✅ | Zero-value setup → connector-mandate recurring journey; no separate capture is sent for a zero-value authorization |
| Setup mandate, zero CIT, automatic capture | ✅ | Zero-value setup → connector-mandate recurring journey |
| Repeat CIT using a saved card | 🔵 | The expanded journey creates and retrieves an HS customer, saves its card, lists saved methods, and pays again with the token. The explicit customer API steps still need a combined sandbox run. |
| Recurring using connector mandate ID | ✅ | Reuses the mandate created by the nonzero setup payment without card data |
| Recurring using network transaction ID | ✅ | Initial CIT → recorded network reference → card-with-NTI MIT journey |
| Recurring using network-token NTI | 🟡 | Planned recurring-reference journey |
| Signed payment webhook replay | 🔵 | Stripe sandbox payment plus two synthetic events. Only the valid signature should apply the failure. Adyen is excluded. |
| Refund | ✅ | Validated Adyen full- and partial-refund submissions |
| Refund reversal | 🔵 | Executable scenario exists, but the current TSYS Transit sandbox rejects immediate reversal as not allowed |
| Full void | ✅ | Voids a manually authorized payment |
| Incremental authorization | ✅ | Adyen 6000 authorization → 8000 adjustment → accepted full capture |
| Partial capture | ✅ | Adyen 6000 authorization → accepted 2500 capture |
| Overcapture | ✅ | Adyen 6000 authorization → accepted 7000 capture |
| External 3DS | ✅ | Stripe payment using synthetic merchant-supplied 3DS proof |
| 3DS redirect challenge | ✅ | Adyen submits a challenge form. Stripe approves inside nested frames. Both use the same HS journey. |
| Frictionless 3DS | 🔵 | Requires a completed payment and frictionless authentication evidence. A browser handoff can occur and must complete without shopper approval. |
| Wallet connector decryption | 🟡 | Planned Google Pay TEST gateway-token journey; runtime token generation required |
| Wallet Hyperswitch decryption | 🟡 | Planned Google Pay TEST direct-token journey; runtime test keys required |
| Wallet merchant decryption | 🟡 | Planned harness decryption of a fresh Google Pay TEST token |
| Partial void | 🟡 | The HS v1 cancel request has no amount. Full void is not partial-void coverage. |

### Picking a 3DS or webhook test

In UI mode, filter for **3DS redirect challenge**, **frictionless 3DS**, or
**external 3DS**. These are separate scenarios because the merchant journeys
differ. For the redirect scenario, **Actions** shows whether the connector form
was submitted or an approval button was clicked. Those two interactions are
not separate payment scenarios.

Filter for **Signed payment webhook** to test incoming event processing. The
suite uses a real sandbox payment and synthetic, signed events. It does not
register a public callback or test provider delivery. A managed local run uses
a disposable signing key for its own HS connector account if there is no
configured key. An external HS target requires the matching sandbox
`connector_webhook_details.merchant_secret` in the approved runtime credential
file. This scenario currently has a Stripe event profile. A credentials entry
alone does not enable another connector.

```text
POST /payments with confirm:true
  -> check success, customer, addresses, browser information, order details and payment fields
Read the payment and its active attempt from the test HS database
  -> check gateway, attempt status, connector transaction ID presence and customer record existence
```

`databaseEvidence.readPayment(payment.payment_id)` returns the recorded `gateway`, `attemptStatus`, `connectorTransactionIdPresent`, and `customerRecordExists`. `databaseEvidence.readMandate(mandateId)` returns only mandate status/type, connector name, and boolean presence checks for processor and payment-method references. Customer contact data and generated reference values are not read into reports. Status is asserted in the spec rather than used to filter the query. Both queries use a read-only session.

Database evidence is automatic only when this runner starts the managed HS stack and its PostgreSQL service. Supplying any `--hs` URL, including localhost, selects an externally managed HS target; database checks then become non-blocking unavailable annotations unless the advanced `HS_DATABASE_URL` override is deliberately supplied. Testers do not need to discover or enter a database URL for integration or sandbox runs. If a journey needs a value to construct its next request, that value is a prerequisite. For example, network-transaction-ID recurring needs the transaction reference to submit the next payment. The report identifies the missing prerequisite when the target cannot provide it.

The database read does not trigger or prove a fresh processor PSync call. It requires the corresponding HS database schema.

## Add coverage

Organize scenarios by resource, operation under test, payment method, and relevant variation. Each spec owns the complete journey, including prerequisites; a capture spec creates its own authorized payment before capturing it.

```text
scenarios/
├── payments/
│   ├── 01-create-confirm/
│   │   ├── card/
│   │   │   ├── one-time/
│   │   │   │   ├── no3ds/
│   │   │   │   │   ├── automatic-capture-create-confirm.spec.ts
│   │   │   │   │   ├── automatic-capture-create-then-confirm.spec.ts
│   │   │   │   │   ├── automatic-capture-declined-card.spec.ts
│   │   │   │   │   ├── automatic-capture-with-billing-descriptor.spec.ts
│   │   │   │   │   ├── automatic-capture-with-payment-account-reference.spec.ts
│   │   │   │   │   ├── guest-automatic-capture-create-confirm.spec.ts
│   │   │   │   │   ├── guest-manual-capture-create-confirm.spec.ts
│   │   │   │   │   ├── manual-capture-create-confirm.spec.ts
│   │   │   │   │   └── manual-capture-create-then-confirm.spec.ts
│   │   │   │   ├── external-three-ds/
│   │   │   │   │   └── automatic-capture-create-confirm.spec.ts
│   │   │   │   └── three-ds/
│   │   │   │       ├── automatic-capture-create-confirm-with-frictionless-authentication.spec.ts
│   │   │   │       └── automatic-capture-create-confirm-with-redirect-challenge.spec.ts
│   │   │   └── recurring/
│   │   │       ├── connector-mandate/
│   │   │           └── no3ds/
│   │   │               ├── nonzero-amount-manual-capture-setup-mandate-then-recurring.spec.ts
│   │   │               ├── nonzero-amount-setup-mandate-then-recurring.spec.ts
│   │   │               └── zero-amount-setup-mandate-then-recurring.spec.ts
│   │   │       └── network-transaction-id/
│   │   │           └── no3ds/
│   │   │               └── setup-mandate-then-recurring.spec.ts
│   │   └── wallet/
│   ├── 02-capture/
│   │   ├── manual-capture-after-redirect-challenge.spec.ts
│   │   ├── overcapture-authorized-payment.spec.ts
│   │   └── partial-capture-authorized-payment.spec.ts
│   ├── 03-cancel/
│   │   ├── full-void-authorized-payment.spec.ts
│   │   └── partial-void-authorized-payment.planned.ts
│   ├── 04-retrieve/
│   │   └── force-sync-payment.spec.ts
│   └── 05-incremental-authorization/
│       └── increase-authorized-amount.spec.ts
├── refunds/
│   ├── create/
│   │   ├── full-refund-after-partial-capture.spec.ts
│   │   ├── full-refund-captured-payment.spec.ts
│   │   ├── partial-refund-after-3ds.spec.ts
│   │   └── partial-refund-after-capture.spec.ts
│   ├── reverse/
│   │   └── reverse-successful-refund-before-settlement.spec.ts
│   └── sync/
│       └── force-sync-card-refund.spec.ts
└── webhooks/
    └── payments/
        └── payment-status-update.spec.ts
```

`automatic-capture-create-confirm.spec.ts` exercises a fully populated one-time inline-confirmation request. Manual-capture specs verify the authorized state and then perform a full capture in the same journey. Mutually exclusive journeys such as mandate setup and SDK checkout have separate specs.

Order item `amount` is per unit: the sum of `amount * quantity` must equal the payment amount. The scenario sends two units at 3000 minor units each and checks the returned item fields. Inline customer creation supplies a fresh customer ID; processor-side customer creation is connector-dependent and is not universally required.

`01-create-confirm/` groups initial payment journeys. In filenames, `create-confirm` means creation with `confirm: true`; `create-then-confirm` means separate requests. Use the explicit filename prefixes `automatic-capture` and `manual-capture`.

Recurring specs belong under their reference mechanism and mandate-setup authentication, for example `recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring.spec.ts`. Each owns mandate setup followed by a subsequent payment. The `no3ds` and `three-ds` branches describe setup authentication, not authentication repeated on the subsequent recurring payment. Add network-transaction-ID variants only where supported.

Later operations have separate directories. Their specs declare required payment state and history, including authentication where relevant, rather than repeating every authorization dimension. Keep capture, cancel, retrieve and refund scenarios flat until implemented method-specific behavior warrants grouping. Wallets use wallet-specific variations instead of universally inheriting card's authentication tree.

Payment retrieval and forced synchronization share `payments/04-retrieve/`, following HS's GET payment endpoint and its `force_sync` option. The refund sync spec verifies retrieval and checks for a correlated processor call when UCS evidence is available.

SDK-driven journeys can share these same payment groupings. Make SDK execution explicit in the filename, for example `automatic-capture-create-then-confirm-with-sdk.spec.ts`, and exercise the actual browser checkout. Reuse shared setup, API operations and checks; keep browser interactions and the journey visible in the spec. SDK setup and implementation will be introduced with the first such scenario.

Planned files and `.gitkeep` directories are extension placeholders, not implemented coverage. Rename a planned file to `.spec.ts` only when implementing it and add its canonical path to `scenarioIds` in `scenarios/catalog.ts`. The spec declares its own metadata and connector-account requirements using `scenarioFromFile(import.meta.url, { title, description, verifies, requirements })`. For authoring, use the exact relative spec path, including any operation number, as the scenario ID in the catalog and connector configuration. See [CONTRIBUTING.md](CONTRIBUTING.md) for the contribution rules.

The remaining planned inventory reserves standalone mandate-setup CIT, partial
void, and network-token recurring. Wallet decryption modes
require separate executable scenarios plus approved Google Pay TEST token and
key material. Planned-file presence does not assert API or connector support.

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for the reference pattern, file boundaries, and review checklist. Before implementing connector differences, follow [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md). The supported public fixture API is `test`, `connector`, `scenario`, `merchant` identifiers, `customers`, `payments`, `paymentMethods`, `refunds`, `webhooks`, `databaseEvidence`, `expected`, `report`, and Playwright's `page` for browser journeys.

Scenarios belong to the shared superset under `scenarios/`. `scenarios/catalog.ts` contains implemented scenario IDs only; each spec owns the metadata displayed in reports. Playwright runs every implemented scenario for each discovered synthetic merchant variant by default. A variant may exclude a scenario only with a nonempty reason. Keep merchant differences in `connectors/`; do not copy scenarios into connector directories. A variant name such as `merchant_01` is only a synthetic configuration label: its merchant, API key, profile, base connector account and route are provisioned once per project worker and reused by that variant's journeys.

- Add one default-exported synthetic merchant definition under `connectors/<connector-id>/merchant_01.ts`; the folder becomes the connector ID and the file becomes the variant name. Add `merchant_02.ts` only for a distinct synthetic behavior. Never document a mapping to a real merchant.
- Do not maintain a scenario allowlist. Newly implemented catalog scenarios run for every variant automatically; exclude only a scenario the variant cannot run, with a nonempty reason.
- Override only the scenarios with genuine request or exact-expectation differences. A scenario cannot be both overridden and excluded.
- Use the shared sandbox card by default; supply optional `card` field overrides only when required by the connector's sandbox.
- Exclude an unsupported scenario explicitly with a nonempty reason. Exclusions appear as skipped tests.
- Add a new shared scenario for a new payment journey. Its function owns the ordered calls and expected results.
- Add a resource-adapter method or setup helper only when the new journey needs it. Resource adapters perform individual calls; they do not decide the journey.

Connector overrides are ordinary data, keyed by shared scenario ID:

```ts
overrides: {
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-confirm": {
    requests: {
      createPayment: {
        "initial-payment": {
          reason: "Connector sandbox requires this request value",
          patch: { metadata: { order_type: "standard" } },
        },
      },
    },
    expectations: {
      "confirmation-fields": {
        reason: "Connector has a documented exact sandbox value",
        patch: { connector_reference_kind: "synthetic-reference" },
      },
    },
  },
},
```

Resource adapters apply request overrides by stable call ID. They omit configured paths first and then recursively patch objects; arrays, scalar values, and `null` replace the shared value. Specs resolve exact-value expectation differences by stable check ID. Unused overrides, duplicate call-ID consumption, bad omit paths, and empty reasons fail the test. Overrides cannot provide executable code or change the journey. See [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md) for the complete contract.

`create-confirm` means a single create request with `confirm:true`; `create-then-confirm` means separate requests. `automatic` and `manual` describe capture mode. The filename identifies the scenario; its code states the full journey.

`scenarios/` contains journeys driven through HS API calls.

## File responsibilities

`test-data/index.ts` exports fresh address, contact, customer, browser and sandbox-card builders plus stable test constants. Specs select builders explicitly and assemble requests themselves. Customer IDs are generated per call. Keep amounts, capture mode, order items, scenario-specific metadata and expected outcomes in each spec; builders do not submit requests or choose journeys.

| File | Responsibility |
| --- | --- |
| `test-data/builders.ts` | Reusable test-data builders and a default sandbox card; no API calls or shared mutable response state. |
| `test-data/constants.ts` | Stable connector-independent test constants. |
| `test-data/index.ts` | Supported import surface for test-data builders and constants. |
| `test-data/requests/<resource>/*.json` | Stable reusable HS request-family fields, grouped by public resource. |
| `scenarios/catalog.ts` | List canonical IDs for typed overrides/exclusions; metadata and setup requirements live in specs. |
| `scenarios/**/*.spec.ts` | Own the complete journey, request data, use of responses, and expected results. |
| `scenarios/**/*.planned.ts` | Reserve an agreed scenario name and location without registering executable coverage. |
| `connectors/<id>/merchant_XX.ts` | Define one automatically discovered synthetic merchant variant and its base connector account using `connectorFromFile`, with optional overrides and reasoned exclusions. All other implemented scenarios run automatically. |
| `connectors/<id>/webhooks/*.json` | Fixed connector-shaped webhook event samples; no credentials or runtime identifiers. |
| `examples/connector.ts` | Compile-checked reference for all supported connector configuration forms; never discovered or executed. |
| `framework/fixtures.ts` | Compose the supported scenario fixtures and keep raw HTTP, credentials and setup details private. |
| `framework/connector.ts` | Define connector authoring data and derive connector and synthetic merchant variant IDs from the module path. |
| `framework/scenario.ts` | Define scenario metadata and derive a catalog-bound scenario ID from the executing spec path. |
| `framework/request.ts` | Clone a neutral JSON request template and apply explicit scenario values without shared mutation. |
| `framework/json.ts` | Define shared JSON value and object types. |
| `framework/api/*.ts` | Make one HS API call for the named public resource with endpoint-appropriate authentication and minimally validate its response. No database reads or journey assertions. |
| `framework/setup/merchant.ts` | Configure UCS and provision the connector variant's worker-scoped merchant, API key, profile, base connector account, and routing rule. |
| `framework/connectors/*.ts` | Load external sandbox credentials, discover connector modules, and resolve typed connector overrides. |
| `framework/evidence/*.ts` | Read optional database facts and correlate masked UCS events. |
| `framework/reporting/report.ts` | Group Playwright steps and attach caller-selected report-safe comparisons. |
| `framework/browser/three-ds/challenge.ts` | Perform the configured processor-hosted browser challenge interaction; the spec owns navigation and outcome assertions. |
| `framework/webhooks/adapters/<id>.ts` | Insert runtime event fields and implement the connector's encoding and signature protocol. |
| `framework/webhooks/replay.ts` | Select the configured webhook adapter and submit its prepared request. |
| `framework/runtime/*.ts` | Resolve runtime configuration, CLI options, target selection and Playwright arguments. |
| `stack/compose.yml` | Configure local services and readiness dependencies. |
| `stack/ucs.Dockerfile` | Add the gRPC health-check executable to the published UCS image. |
| `stack/stack.mjs` | Prepare matching runtime assets and start or stop Compose. |
| `scripts/test-with-s3-credentials.sh` | Download/decrypt Jenkins credentials, run tests, and remove temporary credentials. |
| `playwright.config.ts` | Configure discovery, one project per connector, execution, and reporters. |
| `package.json`, `package-lock.json`, `tsconfig.json` | Commands, dependencies, and compiler settings. |

Connector credentials are read only at runtime. Do not commit credentials, reports, runtime files, or copied production data. API tracing is disabled because it can capture credentials and payment-method data.
