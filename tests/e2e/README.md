# End-to-end tests

These tests exercise payment flows through Hyperswitch and UCS against processor sandbox environments.

## Run locally

Requirements: Node.js 22+, Docker Compose 2.24.4+, and a Hyperswitch-compatible connector credentials JSON file. The Compose override uses the standard `!override` and `!reset` merge tags.

```sh
cd tests/e2e
npm ci
npx playwright install chromium
npm run stack:up
CONNECTOR_AUTH_FILE_PATH=/path/to/connector-auth.json npm test
```

Open the HTML report with `npx playwright show-report`. Stop the isolated stack with `npm run stack:down`; database volumes are retained.

Stack startup runs migrations, then seeds a missing `payment_callback` config with `{"mode":"migration"}` before starting HS. Existing callback policies are preserved. Recent HS images refuse to start without this config. If tests fail on `GET /configs/ucs_enabled` with a transport error, check that HS is healthy and that `HS_BASE_URL` (default `http://127.0.0.1:8080`) points to it. Start or repair the Compose stack with `npm run stack:up` before rerunning payments.

### Use locally built HS and UCS

Connector developers can run the same scenarios against services built from
their local source without changing the framework or building test-specific
images:

1. Start UCS locally from this directory or the repository root:

   ```sh
   CS__SERVER__HOST=127.0.0.1 CS__METRICS__HOST=127.0.0.1 CS__METRICS__PORT=9091 \
     cargo r -p grpc-server
   ```

   UCS listens on `127.0.0.1:8000`. The separate metrics port leaves
   `8080` available for HS. Targeting `grpc-server` selects the server
   binary when invoking Cargo from the workspace.

2. Configure the local HS process to use that UCS endpoint, then start HS and
   its database.
3. From `tests/e2e`, run:

```sh
CONNECTOR_AUTH_FILE_PATH=/absolute/path/to/sandbox-credentials.json \
  npm run test:local -- --project adyen/merchant_01
```

The default targets are HS at `127.0.0.1:8080` and PostgreSQL at
`127.0.0.1:15432`. Override ports without changing source:

```sh
HS_PORT=9090 HS_DB_PORT=5433 \
CONNECTOR_AUTH_FILE_PATH=/absolute/path/to/sandbox-credentials.json \
  npm run test:local -- --project adyen/merchant_01
```

For non-default local database credentials, set `HS_BASE_URL`,
`HS_DATABASE_URL`, and, when required, `HS_ADMIN_API_KEY`. The tests
intentionally accept no UCS URL: payment calls must enter through HS, and the
developer's HS configuration owns the HS-to-UCS connection. Pointing the test
runner directly at UCS would bypass the integration being tested.

`test:local` is a guard around the normal Playwright command. It accepts only
loopback HS and database addresses, requires an absolute credential-file path,
rejects `UCS_ENVIRONMENT=production`, and refuses to run when `CI` is enabled.
It does not start or stop either server, read or copy credential contents, or
alter the existing `npm test`, `test:s3`, and Compose/Jenkins paths.

`HS_IMAGE` and `UCS_IMAGE` select container images. Defaults are pinned to tested immutable digests in `stack/stack.mjs`; supporting service images and the gRPC health probe are also pinned. Update pins deliberately and rerun the sandbox scenario. The versioned Diesel installer is checked against its recorded SHA-256 before execution; that installer also verifies the platform binary checksum. Configuration and migrations come from the matching Hyperswitch source revision, cached after the first run. `HS_SOURCE_DIR` can supply an existing matching checkout; `HS_REF` can explicitly select its revision. Use reviewed versions or digests for image overrides in Jenkins.

HS uses its supported `ROUTER__...` environment overrides; upstream TOML is unchanged. The UCS wrapper adds the standard gRPC health probe, and Compose starts HS after UCS is healthy. Redis is internal to the Compose network; PostgreSQL binds to loopback on `HS_DB_PORT` (default `15432`). `HS_PORT` sets the local HS port (default `8080`).

Stack startup discovers synthetic merchant definitions under `connectors/<connector>/merchant_XX.ts` and configures HS's `ucs_only_connectors` from their connector folders. Adding a merchant file therefore also selects UCS-only execution for its connector; there is no separate connector list. Restart the stack after changing merchant files. Playwright and stack startup use the same loader.

Merchant setup enables UCS before payment calls. Merchant, profile, API-key, connector-account, and routing administration remain HS operations. The scenario verifies the payment's recorded UCS gateway. Response metadata and database state describe the payment, so neither alone proves a fresh UCS PSync call. Proving an individual flow requires its correlated UCS events; the current scenario does not assert a fresh PSync call.

## Report

Each test shows **Scenario** and **Verifies** descriptions, ordered API steps, and expected/actual comparison attachments. Group one API call and its assertions inside `report.step(...)`. It displays the call, the checks, and then the correlated audit evidence, including when a check fails. The scenario still owns every call and assertion.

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

For Jenkins, provide an AWS identity with access to the encrypted object, `CONNECTOR_AUTH_S3_URI`, and either a secret file path in `CONNECTOR_AUTH_PASSPHRASE_FILE` or the `CONNECTOR_AUTH_PASSPHRASE` secret used by HS Cypress. If both are supplied, the file takes precedence. With AWS CLI and GnuPG available:

```sh
npm run test:s3
```

The command downloads and decrypts into a private temporary directory, runs `npm test` with `CONNECTOR_AUTH_FILE_PATH`, and removes the downloaded and decrypted files on exit, including test failures. It forwards test arguments, such as `npm run test:s3 -- --grep adyen`. The URI and passphrase come from Jenkins configuration, not this repository; no Jenkins pipeline is included. If Jenkins already provides a decrypted JSON secret file, set `CONNECTOR_AUTH_FILE_PATH` and run `npm test` directly. Do not include downloaded or decrypted files in test artifacts.

## Scenarios

Before payment calls, fixtures create an isolated merchant, issue an API key expiring in one hour, use its default business profile (or create one if absent), create the sandbox connector account, and activate a single-connector routing rule. Setup validates the returned merchant association, profile, sandbox mode, and enabled payment methods.

Each scenario declares `paymentMethodsEnabled`, which is sent as the connector account's `payment_methods_enabled`. The current scenario enables card credit only. Declare additional methods in scenarios that exercise them; the common setup does not assume every test uses cards. Optional merchant contact fields, webhook subscriptions, parent merchants, tokenization, and mandate settings are not prerequisites for this fresh-card scenario and are not enabled implicitly. Customer creation belongs in a journey that actually uses a customer.

The implemented Adyen scenario requires `succeeded` in the create/confirm response, the full amount received, and zero amount left capturable. It includes inline customer creation, full billing and shipping, browser information, description, metadata, a merchant order reference and order items. It checks their returned values, merchant/profile ownership, one attempt, a normalized return URL, null error/mandate fields, generated reference presence, then verifies the recorded charged attempt through UCS and existence of the associated customer record. Generated processor references are reported only as presence checks. It does not retrieve or synchronize the payment, accept `processing`, poll through intermediate states, or exercise failure scenarios.

Each file contains one complete shared scenario. Read it top to bottom to see the requests, response checks, polling, and database evidence. Calls run in the order written.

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
  const recorded = await payments.readRecordedPayment(payment.payment_id);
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

Responses are ordinary objects. Any returned field can be passed to a later operation using normal TypeScript variables. Requests use HS API field names. Operations apply configured connector request differences before sending; they do not duplicate the full HS API schema or add payment defaults. The shared operations use the provisioned merchant's server API key.

Use native Playwright `expect` for equality, partial nested objects, arrays, ranges and other assertions. `report.check(name, { actual, expected }, assertion)` runs the supplied assertion and attaches those selected values even if it fails. It does not interpret matchers or define another assertion language. Mutating requests are never retried automatically.

Choose `toMatchObject` for partial nested objects and `toEqual` for exact object/array equality. A range can use `report.check("Amount received > 0", { actual: response.amount_received, expected: 0 }, ({ actual, expected }) => expect(actual).toBeGreaterThan(expected))`. Expected/actual values are explicitly selected for the report: do not attach entire payment responses, credentials or card data. Use boolean presence checks for sensitive references. The scenario still owns all matching logic.

Twenty-one shared specs are implemented: six one-time No3DS journeys, browser
3DS and external 3DS, three connector-mandate variants, card-with-NTI recurring,
saved-card repeat CIT, full void, partial capture, overcapture, incremental
authorization, forced payment synchronization, full and partial refund, and
refund reversal. Manual-capture journeys submit a full capture and assert its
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
| One-time payment, automatic capture | ✅ | Inline and separate confirmation variants |
| Setup mandate, nonzero CIT, manual capture | ✅ | Setup → accepted full-capture request → connector-mandate recurring journey; Adyen capture completion is asynchronous |
| Setup mandate, nonzero CIT, automatic capture | ✅ | Nonzero setup followed by an off-session recurring charge |
| Setup mandate, zero CIT, manual capture | ✅ | Zero-value setup → connector-mandate recurring journey; no separate capture is sent for a zero-value authorization |
| Setup mandate, zero CIT, automatic capture | ✅ | Zero-value setup → connector-mandate recurring journey |
| Repeat CIT using a saved card | ✅ | Adyen initial CIT → customer payment-method listing → payment-token repeat CIT |
| Recurring using connector mandate ID | ✅ | Reuses the mandate created by the nonzero setup payment without card data |
| Recurring using network transaction ID | ✅ | Initial CIT → recorded network reference → card-with-NTI MIT journey |
| Recurring using network-token NTI | 🟡 | Planned recurring-reference journey |
| Webhook | 🟡 | Planned authenticated payment-status webhook verification |
| Refund | ✅ | Validated Adyen full- and partial-refund submissions |
| Refund reversal | 🔵 | Executable scenario exists, but the current TSYS Transit sandbox rejects immediate reversal as not allowed |
| Full void | ✅ | Voids a manually authorized payment |
| Incremental authorization | ✅ | Adyen 6000 authorization → 8000 adjustment → accepted full capture |
| Partial capture | ✅ | Adyen 6000 authorization → accepted 2500 capture |
| Overcapture | ✅ | Adyen 6000 authorization → accepted 7000 capture |
| External 3DS | ✅ | Stripe payment using synthetic merchant-supplied 3DS proof |
| 3DS | ✅ | Completes the real processor-hosted browser challenge and verifies the final charged payment |
| Wallet connector decryption | 🟡 | Planned Google Pay TEST gateway-token journey; runtime token generation required |
| Wallet Hyperswitch decryption | 🟡 | Planned Google Pay TEST direct-token journey; runtime test keys required |
| Wallet merchant decryption | 🟡 | Planned harness decryption of a fresh Google Pay TEST token |
| Partial void | 🟡 | Planned partial void of an authorized payment |

```text
POST /payments with confirm:true
  -> check success, customer, addresses, browser information, order details and payment fields
Read the payment and its active attempt from the test HS database
  -> check gateway, attempt status, connector transaction ID presence and customer record existence
```

`payments.readRecordedPayment(payment.payment_id)` returns the recorded `gateway`, `attemptStatus`, `connectorTransactionIdPresent`, and `customerRecordExists`. `payments.readRecordedMandate(mandateId)` returns only mandate status/type, connector name, and boolean presence checks for processor and payment-method references. Customer contact data and generated reference values are not read into reports. Status is asserted in the spec rather than used to filter the query. Both queries use a read-only session; an existing stack should also supply SELECT-only credentials through `HS_DATABASE_URL` for least privilege. The local default remains the stack's database account.

The database read does not trigger or prove a fresh processor PSync call. It requires the corresponding HS database schema.

## Stripe core payment scenarios

The Stripe-only card specs are named `stripe-*.spec.ts` and live alongside the relevant operations under `scenarios/payments/` and `scenarios/refunds/`. They create one merchant, Stripe connector account, and customer per Playwright worker. Each case creates a fresh payment with that customer ID. A restarted worker creates its own account and customer. The decline, descriptor, and refund sync cases use correlated audit events from the local UCS container to verify the processor calls. Shared journeys such as guest and mandate tests keep the setup required by their assertions. Playwright includes this group only for Stripe and replaces six older Stripe journeys with its expanded variants. Playwright excludes these files from the other connector projects.

Stripe's core card configuration follows the Cypress sandbox data: Non-3DS uses `378282246310005`, 3DS uses `4000002500003155`, and both use expiry `10/50`, CVC `737`, cardholder `morino`, and USD. The `threeDsCard` configuration applies only to the browser challenge variants; external-3DS proof retains its separate sandbox card.

| Scenario | Executable variants |
| --- | --- |
| Non-3DS automatic capture | Combined create+confirm and separate create → confirm, then retrieve |
| Non-3DS shipping cost | Separate create → confirm → retrieve; amount 6000 + shipping 50 = received 6050 |
| Non-3DS manual full capture | Combined and separate confirmation → retrieve requires_capture → capture 6000 → retrieve |
| Non-3DS manual partial capture | Combined and separate confirmation → retrieve requires_capture → capture 2000 → retrieve |
| 3DS automatic capture | Combined and separate confirmation → requires_customer_action → browser authentication → retrieve |
| 3DS manual full/partial capture | Combined and separate confirmation → browser authentication → retrieve requires_capture → capture 6000 or 2000 → retrieve |

These Stripe extensions follow the supplied Cypress checkout's `cypress-tests/cypress/e2e/configs/Payment/Stripe.js`, NoThreeDS/ThreeDS capture specs, and `cypress/support/redirectionHandler.js`. Sandbox validation on 2026-12-07 passed the 24 existing enabled Stripe cases and the five card follow-ups: refund sync, decline, billing descriptor, and Visa and Amex payment account references. Five test variants remain excluded based on the sandbox results: overcapture, incremental authorization, both zero-amount mandate variants, and refund reversal. TypeScript and all 14 framework tests also passed. Stripe uses the stack's UCS-only routing; Playwright does not write Superposition rollout configs or wait for their propagation. HS starts after callback-policy initialization. Browser authentication follows the Cypress Stripe handler: the outer iframe is selected by its `/three-ds-2-challenge-` source path to exclude Stripe's controller and metrics frames, then its nested iframe and `#test-source-authorize-3ds` success button. The other connector configurations and their shared journey expectations are unchanged.

From `tests/e2e`, with the sandbox stack running and `CONNECTOR_AUTH_FILE_PATH` configured:

```sh
npm test -- --project stripe/merchant_01
```

## Add coverage

Organize scenarios by resource, operation under test, payment method, and relevant variation. Each spec owns the complete journey, including prerequisites; a capture spec creates its own authorized payment before capturing it.

```text
scenarios/
├── payments/
│   ├── 01-create-confirm/
│   │   ├── card/
│   │   │   ├── one-time/
│   │   │   │   ├── stripe-core-card-payments.spec.ts
│   │   │   │   ├── no3ds/
│   │   │   │   │   ├── automatic-capture-create-confirm.spec.ts
│   │   │   │   │   ├── automatic-capture-create-then-confirm.spec.ts
│   │   │   │   │   ├── guest-automatic-capture-create-confirm.spec.ts
│   │   │   │   │   ├── guest-manual-capture-create-confirm.spec.ts
│   │   │   │   │   ├── manual-capture-create-confirm.spec.ts
│   │   │   │   │   ├── manual-capture-create-then-confirm.spec.ts
│   │   │   │   │   └── stripe-card-response-fields.spec.ts
│   │   │   │   ├── external-three-ds/
│   │   │   │   │   └── automatic-capture-create-confirm.spec.ts
│   │   │   │   └── three-ds/
│   │   │   │       └── automatic-capture-create-confirm.spec.ts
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
│   │   ├── overcapture-authorized-payment.spec.ts
│   │   └── partial-capture-authorized-payment.spec.ts
│   ├── 03-retrieve/
│   │   └── force-sync-payment.spec.ts
│   ├── 04-cancel/
│   │   ├── full-void-authorized-payment.spec.ts
│   │   └── partial-void-authorized-payment.planned.ts
│   └── 05-incremental-authorization/
│       └── increase-authorized-amount.spec.ts
└── refunds/
    ├── create/
    │   ├── full-refund-captured-payment.spec.ts
    │   ├── partial-refund-after-capture.spec.ts
    │   └── stripe-card-refunds-after-capture.spec.ts
    ├── retrieve/
    │   └── stripe-card-refund-sync.spec.ts
    ├── reverse/
    │   └── reverse-successful-refund-before-settlement.spec.ts
    └── sync/
```

`automatic-capture-create-confirm.spec.ts` exercises a fully populated one-time inline-confirmation request. Manual-capture specs verify the authorized state and then perform a full capture in the same journey. Mutually exclusive journeys such as mandate setup and SDK checkout have separate specs.

Order item `amount` is per unit: the sum of `amount * quantity` must equal the payment amount. The scenario sends two units at 3000 minor units each and checks the returned item fields. Inline customer creation supplies a fresh customer ID; processor-side customer creation is connector-dependent and is not universally required.

`create-confirm/` groups initial payment journeys. In filenames, `create-confirm` means creation with `confirm: true`; `create-then-confirm` means separate requests. Use the explicit filename prefixes `automatic-capture` and `manual-capture`.

Recurring specs belong under their reference mechanism and mandate-setup authentication, for example `recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring.spec.ts`. Each owns mandate setup followed by a subsequent payment. The `no3ds` and `three-ds` branches describe setup authentication, not authentication repeated on the subsequent recurring payment. Add network-transaction-ID variants only where supported.

Later operations have separate directories. Their specs declare required payment state and history, including authentication where relevant, rather than repeating every authorization dimension. Keep capture, cancel, retrieve and refund scenarios flat until implemented method-specific behavior warrants grouping. Wallets use wallet-specific variations instead of universally inheriting card's authentication tree.

Payment retrieval and forced synchronization share `payments/03-retrieve/`, following HS's GET payment endpoint and its `force_sync` option. Refund submission is separate from refund synchronization: a connector may accept an asynchronous refund without supporting the HS refund-sync operation.

SDK-driven journeys can share these same payment groupings. Make SDK execution explicit in the filename, for example `automatic-capture-create-then-confirm-with-sdk.spec.ts`, and exercise the actual browser checkout. Reuse shared setup, API operations and checks; keep browser interactions and the journey visible in the spec. SDK setup and implementation will be introduced with the first such scenario.

Planned files and `.gitkeep` directories are extension placeholders, not implemented coverage. Rename a planned file to `.spec.ts` only when implementing it and add its canonical path to `scenarioIds` in `scenarios/catalog.ts`. The spec declares its own metadata and connector-account requirements using `scenarioFromFile(import.meta.url, { title, description, verifies, requirements })`. The framework derives its ID from the file path and fails discovery when the catalog entry is absent or different; blank metadata also fails registration.

The remaining planned inventory reserves standalone mandate-setup CIT, partial
void, network-token recurring and webhook verification. Wallet decryption modes
require separate executable scenarios plus approved Google Pay TEST token and
key material. Planned-file presence does not assert API or connector support.

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for the reference pattern, file boundaries, and review checklist. Before implementing connector differences, follow [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md). The supported public fixture API is `test`, `connector`, `scenario`, `merchant` identifiers, `payments`, `refunds`, `expected`, `report`, and Playwright's `page` for actual browser journeys.

Scenarios belong to the shared superset under `scenarios/`. `scenarios/catalog.ts` contains implemented scenario IDs only; each spec owns the metadata displayed in reports. Playwright runs every implemented scenario for each discovered synthetic merchant variant by default. A variant may exclude a scenario only with a nonempty reason. Keep merchant differences in `connectors/`; do not copy scenarios into connector directories. A variant name such as `merchant_01` is only a synthetic configuration label: setup creates a fresh merchant for every test.

- Add one default-exported synthetic merchant definition under `connectors/<connector-id>/merchant_01.ts`; the folder becomes the connector ID and the file becomes the variant name. Add `merchant_02.ts` only for a distinct synthetic behavior. Never document a mapping to a real merchant.
- Do not maintain a scenario allowlist. Newly implemented catalog scenarios run for every variant automatically; exclude only a scenario the variant cannot run, with a nonempty reason.
- Override only the scenarios with genuine request or exact-expectation differences. A scenario cannot be both overridden and excluded.
- Use the shared sandbox card by default; supply optional `card` field overrides only when required by the connector's sandbox.
- Exclude an unsupported scenario explicitly with a nonempty reason. Exclusions appear as skipped tests.
- Add a new shared scenario for a new payment journey. Its function owns the ordered calls and expected results.
- Add reusable operations or setup helpers when the new journey needs them. Operation helpers perform individual calls; they do not decide the journey.

Connector overrides are ordinary data, keyed by shared scenario ID:

```ts
overrides: {
  "payments/create-confirm/card/one-time/no3ds/automatic-capture-create-confirm": {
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

Operations apply request overrides by stable call ID. They omit configured paths first and then recursively patch objects; arrays, scalar values, and `null` replace the shared value. Specs resolve exact-value expectation differences by stable check ID. Unused overrides, duplicate call-ID consumption, bad omit paths, and empty reasons fail the test. Overrides cannot provide executable code or change the journey. See [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md) for the complete contract.

`create-confirm` means a single create request with `confirm:true`; `create-then-confirm` means separate requests. `automatic` and `manual` describe capture mode. The filename identifies the scenario; its code states the full journey.

`scenarios/` contains journeys driven through HS API calls.

## File responsibilities

`test-data.ts` supplies fresh address, contact, customer, browser and sandbox-card data. Specs select factories explicitly and assemble requests themselves. Customer IDs are generated per call. Keep amounts, capture mode, order items, scenario-specific metadata and expected outcomes in each spec; data factories do not submit requests or choose journeys.

| File | Responsibility |
| --- | --- |
| `test-data.ts` | Reusable test-data factories and a default sandbox card; no API calls or shared mutable response state. |
| `scenarios/catalog.ts` | List canonical IDs for typed overrides/exclusions; metadata and setup requirements live in specs. |
| `scenarios/**/*.spec.ts` | Own the complete journey, request data, use of responses, and expected results. |
| `scenarios/**/*.planned.ts` | Reserve an agreed scenario name and location without registering executable coverage. |
| `connectors/<id>/merchant_XX.ts` | Define one automatically discovered synthetic merchant variant using `connectorFromFile`, with optional overrides and reasoned exclusions. All other implemented scenarios run automatically. |
| `examples/connector.ts` | Compile-checked reference for all supported connector configuration forms; never discovered or executed. |
| `framework/connector-registry.ts` | Discover connector modules and validate duplicate IDs, scenario references, overrides and exclusions. |
| `framework/connector.ts` | Derive and brand connector and synthetic merchant variant IDs from the module path. |
| `framework/types.ts` | Define scenario metadata and data-only connector configuration types, including processor-hosted 3DS challenge data. |
| `framework/scenario.ts` | Build the catalog-bound resolver that derives a branded scenario ID from the executing spec path. |
| `framework/fixtures.ts` | Standard Playwright fixtures apply exclusions, provision context, and release resources. Export a typed public API without internal HTTP/keys/polling. No payment sequence. |
| `framework/payment-operations.ts` | Execute individual payment operations and return responses; expose recorded-payment and mandate reads. |
| `framework/merchant-setup.ts` | Configure UCS and provision the merchant, API key, profile, connector account, and routing rule. |
| `framework/hyperswitch-client.ts` | Send authenticated HS HTTP requests and handle transport/HTTP errors. |
| `framework/ucs-audit.ts` | Correlate and attach UCS's existing masked structured events; never attach raw logs. |
| `framework/report.ts` | Group API steps, attach selected expected/actual values around native assertions, then attach correlated audit evidence, including on failure. |
| `framework/payment-records.ts` | Read payment and mandate state from the dedicated test database. Generated references may be returned only for immediate use by a journey; reports must expose presence/equality booleans, never their values. |
| `framework/connector-credentials.ts` | Load external sandbox credentials. |
| `framework/configuration.ts` | Resolve runtime URLs and options. |
| `stack/compose.yml` | Configure local services and readiness dependencies. |
| `stack/ucs.Dockerfile` | Add the gRPC health-check executable to the published UCS image. |
| `stack/stack.mjs` | Prepare matching runtime assets and start or stop Compose. |
| `scripts/test-with-s3-credentials.sh` | Download/decrypt Jenkins credentials, run tests, and remove temporary credentials. |
| `playwright.config.ts` | Configure discovery, one project per connector, execution, and reporters. |
| `package.json`, `package-lock.json`, `tsconfig.json` | Commands, dependencies, and compiler settings. |

Connector credentials are read only at runtime. Do not commit credentials, reports, runtime files, or copied production data. API tracing is disabled because it can capture credentials and payment-method data.
