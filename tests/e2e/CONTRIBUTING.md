# Extending the E2E suite

Read [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md) before adding connector-specific request or expected-value differences. It defines the stable per-call IDs and deterministic patch/omit semantics required for multi-call scenarios.

Start with `scenarios/payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-confirm.spec.ts`. It is the reference for new API scenarios. Use ordinary TypeScript variables and the exported Playwright fixtures; there is no step language or hidden payment sequence.

## Design complete merchant journeys

Keep the suite small and rigorous. One scenario represents one merchant-visible journey from required setup through its meaningful outcome; it can contain several API calls and assertion groups. A manual-capture scenario therefore authorizes and captures, a connector-mandate recurring scenario establishes and consumes the mandate, and a refund scenario creates the payment before proving the refund. Do not split a journey merely by endpoint, setup step, field or assertion. Add another scenario only for a materially different behavior, state transition, integration path or risk. If the existing journey already observes the behavior, strengthen its request and assertions instead.

Derive folders and names from the HS public resource/operation, HS/UCS domain types, established payment terminology and the nearest existing scenario—in that order. Organize broad to narrow, use lowercase kebab-case, and make the full path describe the distinguishing merchant behavior and outcome. Shared paths never use a connector name or internal implementation term. A new folder axis requires an authoritative documented concept and an explanation of why the existing taxonomy cannot represent it. Before adding a matrix, name the distinct check each case contributes. For example, a full refund after a partial capture verifies that the refund uses the amount captured. Changing how the payment reached the same state is useful when that change exercises a different path in the operation under test.

Use this guide for design decisions, whether you write the scenario yourself or use an AI assistant. The authoring skill points contributors to this guide and the closest implemented example.

## One supported contribution pattern

1. Rename the agreed `.planned.ts` placeholder to `.spec.ts`, or add one shared spec under resource/operation/payment-method and the relevant variation. Add only its exact relative spec path without `.spec.ts` to `scenarioIds` in `scenarios/catalog.ts`; planned scenarios do not belong in the catalog.
2. Import `test` and the catalog-bound `scenarioFromFile` export. Declare the title, description, verification intent and connector-account requirements in the spec with `scenarioFromFile(import.meta.url, { title, description, verifies, requirements })`, then call `test.use({ scenario })`. The resolver derives the ID from the spec path and fails discovery if its catalog entry is absent. Do not construct unregistered scenario objects, import or loop over connectors: Playwright projects run every discovered spec once for every synthetic merchant variant under `connectors/<id>/`.
3. Write the calls in execution order using the public fixture for each resource, such as `customers`, `payments`, or `refunds`. Group each call and its checks in `report.step(...)`; it attaches audit evidence afterward, including on failure. Build request bodies with `request("<fixture>.json", { ...scenarioValues })`. Keep lifecycle choices, use of returned values, and expected outcomes visible in the spec.
   Start every executable spec with its scenario declaration after the imports. Its metadata must explain the distinctive behavior, API sequence, expected outcome and coverage limits; reports consume those same values. Add a comment only for information the declaration and executable code do not already explain.
4. Import native `expect` from `@playwright/test`. Use `report.check(name, { actual, expected }, ({ actual, expected }) => expect(actual).toMatchObject(expected))` for reported assertions, choosing the native matcher appropriate to the check. Select only report-safe values; never pass the complete payment response or card/authentication data. The helper attaches the same comparison on pass or failure and does not choose a matcher.
5. For an asynchronous scenario, use native Playwright `expect.poll` with an explicit timeout and read-only retrieval inside the spec. `retrievePayment` makes one GET. Do not retry mutations. Keep the final selected values in the reported comparison; the current immediate-success scenario does not poll.
6. Run `npm run check`, `npm run list`, and the new spec against the sandbox. An empty placeholder does not count as coverage.

Use a new variable for each response and pass fields directly to the next operation. Responses are not automatically stored in shared state. Journeys in one connector merchant variant reuse its worker-scoped merchant, API key, profile, base connector account and route. Payments, saved instruments and transaction state remain isolated per test. Give each journey that needs a customer a fresh customer. A test may create one inline with its payment or use the test-scoped `customer` fixture when it needs an existing customer resource. A guest journey creates no customer. Reuse the same customer within a journey when proving saved-card or mandate reuse. Keep request amounts, addresses, and expected outcomes fixed; generated journey identifiers are created only for isolation.

## Request data

Reusable endpoint request data lives under `test-data/requests/<resource>/`. Use one fixture for one materially different request shape, not one fixture for every journey. Automatic capture, manual capture, void and refund journeys can all begin with `payments/card-payment.json`; the spec explicitly supplies `confirm`, `authentication_type`, `capture_method`, customer/card data and any scenario-specific fields.

```ts
const payment = await payments.createPayment(
  "payment-for-void",
  request("payments/card-payment.json", {
    profile_id: merchant.profileId,
    confirm: true,
    authentication_type: "no_three_ds",
    capture_method: "manual",
    payment_method_data: { card: createCard(connector.card) },
    customer,
  }),
);
```

`request` recursively applies the values shown at the call site and returns a fresh object. Arrays and scalar values are replaced. It never mutates imported JSON and rejects unresolved `{{placeholder}}` strings. Pass runtime values such as `payment.payment_id` explicitly; there is no global-state or placeholder interpolation.

The JSON fixture owns neutral reusable fields. The spec owns the business journey and every choice that changes its meaning. Do not move confirmation, capture, 3DS, mandate or customer decisions into a generic helper. Fixed connector protocol samples such as webhook payloads live under `connectors/<id>/webhooks/`. Cards, addresses, customers and generated references remain fresh values from `test-data/index.ts`.

Judge completeness from the composed request, not JSON line count alone. A request fixture must contain every stable, reusable field for that request family. The spec must visibly add fresh identifiers, payment-method data and choices that define the journey. Do not keep unused speculative templates, bypass an existing request fixture with a duplicate object literal, or copy deprecated and connector-specific fields merely because an older suite sent them.

Do not add a generic `test-data/responses/` directory for live API outcomes. Responses are generated runtime state; each spec selects and asserts its stable expected fields at the point where the response is consumed. Store a JSON payload only when it is itself fixed input to an external protocol, such as a synthetic webhook event.

## What changes for each contribution

| Contribution | Expected change |
| --- | --- |
| Another journey using existing resource adapters | One path-matched catalog entry and one shared spec resolved with `scenarioFromFile`. No fixture or adapter changes. |
| Another connector | One `connectors/<connector-id>/merchant_01.ts` default export and external sandbox credentials. Discovery registers it automatically. Restart the stack to apply UCS-only routing. |
| A processor-required request difference | Data in that connector's override for the shared scenario ID. |
| Unsupported behavior | An exclusion on the connector with a reason; the shared test remains registered and reports skipped. |
| A genuinely new HS endpoint | Add one small method to its resource adapter under `framework/api/` (`payments.ts` for `/payments`). It forwards API fields, validates the response shape, and returns the full response. It does not call other mutating operations. |
| A new resource family | Add its resource adapter and fixture, reusing the HTTP client and assertions: for example, `/refunds` uses `api/refunds.ts` and the `refunds` fixture. Keep its journey in the spec. |
| Another sandbox 3DS page with an existing interaction | Set the test card and exact frame/control selectors in `threeDsChallenge`. Run the existing redirect-challenge spec for that connector. |

### 3DS in Playwright

Keep redirect challenge, frictionless authentication, and external proof
separate. A challenge requires a real browser action and return to the merchant.
Frictionless authentication requires evidence from HS that authentication
actually occurred. External 3DS supplies authentication proof in the payment
request. A different issuer frame hierarchy does not make a new payment journey.
Use Playwright locators and observable browser conditions. Follow the redirect
returned by HS as supplied and check the merchant return origin and path. Make
the HS address reachable through the managed stack configuration. If neither
shared interaction can model a real sandbox page, discuss it before
extending the framework. Do not add connector-name branching or fixed sleeps.

New endpoints necessarily need a resource-adapter method; adding an ordinary scenario must not require editing a dispatcher or connector execution code. Its catalog entry is only the canonical ID; the spec owns metadata, setup requirements and the journey. Do not add an unimplemented method in anticipation of future coverage.

## Connector differences

Keep sandbox cards, challenge controls, and connector field mappings in the relevant connector definition. Enabling an existing journey for one connector should normally change only that connector's definition. A new shared journey changes the contract for all projects. Explain which behavior is genuinely shared and why any other connector definition or framework API must change.

Every runnable shared case is eligible by default. Record an explicit connector exclusion when a connector or sandbox cannot supply an input or behavior essential to the journey. Name the missing prerequisite in the reason. Use a narrow expectation override for a documented difference, such as an asynchronous intermediate response. Keep the final outcome explicit. An omitted capability flag or fixture must not silently remove a case or an assertion. If cases inside a single spec need different exclusions, first keep only the cases that exercise distinct contracts. Use separate specs when they represent distinct journeys. Add case-level configuration only when a shared spec genuinely needs that scope.

Use the builders exported by `test-data/index.ts` for reusable address, contact, customer, browser, card and order-item values. Call them inside each test to obtain fresh objects and customer IDs. Use `createReference("order")` for an isolated synthetic order reference and `createOrderItem({ quantity: 2, amount: 3000 })` for an order item whose amount and quantity remain explicit. Keep scenario-specific request values, capture mode, metadata and expected results visible in the spec. `createCard(connector.card)` selects the shared sandbox card plus optional connector-specific field overrides. Do not create a builder or helper that silently assembles an entire payment request or performs multiple API calls.

Connector definitions contain data only. Every overridable operation call and exact-value check has a stable ID. Request overrides are applied by the corresponding operation: omit paths first, then recursive object patching, with arrays, scalars and `null` replaced. Specs resolve expectation patches through the `expected` fixture. Unused or ambiguous configuration fails at runtime. Follow [CONNECTOR_OVERRIDES.md](CONNECTOR_OVERRIDES.md); specs do not implement their own merging.

Shared assertions are the scenario's contract. Connector configuration cannot replace expected outcomes or relax routing checks. If behavior differs materially, model a distinct shared scenario or record an unsupported scenario with a reason. Do not accept a failure status merely to obtain a green test.

Use the spec's exact relative path below `scenarios/`, including any operation number and without `.spec.ts`, as its scenario ID. Use that same ID in the catalog, overrides, and exclusions. Operation numbers control file order. Each journey remains independently runnable. The resolver derives the ID from the spec path. Use the typed catalog key in each synthetic merchant configuration. Every implemented catalog scenario runs for every synthetic merchant variant by default. Exclude only a scenario the variant cannot run, with a nonempty reason; an override and exclusion cannot target the same scenario. Never record a mapping from a synthetic variant to a real merchant.

## Boundaries

- Specs own call order and expected business outcomes. They use public fixtures and shared resource adapters, not raw HTTP clients, API keys, SQL, or custom reporting.
- Fixtures own setup and cleanup only. The public fixture type excludes raw HTTP, server keys, override internals, and generic polling callbacks.
- Only author-facing modules live directly under `framework/`. Internal modules are grouped by responsibility under `api/`, `setup/`, `connectors/`, `evidence/`, `reporting/`, `browser/`, `webhooks/`, and `runtime/`; unit tests mirror those boundaries under `framework/__tests__/`. Executable merchant journeys live only under `scenarios/` as `.spec.ts`.
- Connector webhook payload samples live beside their connector under `connectors/<id>/webhooks/`. Connector protocol adapters under `framework/webhooks/adapters/` insert runtime references and sign the exact submitted bytes. `framework/webhooks/replay.ts` only selects the configured adapter and submits its prepared request.
- Resource adapters under `framework/api/` own individual API calls. They do not read the database, assert business outcomes, poll, or compose journeys. HTTP retries and redirects are disabled. The HTTP client validates that responses are JSON objects; resource adapters validate fields needed for their returned types.
- Native Playwright assertions in specs own comparisons. `report.check` only groups the assertion and attaches selected expected/actual values. Database helpers return facts; the spec asserts what those facts must be.
- Evidence modules own read-only DB checks and correlation of masked UCS events to the HS request. The report displays evidence for people reading the run. Keep assertions independent of attachment names, bodies, and ordering. When a journey needs connector evidence, use a typed evidence lookup for the selected facts and include an unavailable reason when it cannot obtain them.
- DB and UCS evidence used for verification is optional. Annotate unavailable evidence and keep API assertions running. Fail when observed facts disagree with the expectation. Report exactly which verification was unavailable. A successful refund GET verifies retrieval. A correlated refund-sync event verifies the connector call. If a value is needed to build the next request, it is a journey prerequisite. Prefer getting it through the public API. If an enabled journey cannot obtain that value from a supported source, fail with the missing prerequisite. Use an explicit connector exclusion with a reason when the sandbox cannot support the journey.
- Request bodies follow HS's API. The suite accepts additional fields instead of mirroring or inventing a complete request schema.

Contributors can deliberately bypass a TypeScript API by importing unrelated modules. Types, the reference spec, and review define the supported approach; source-scanning scripts are not used to police arbitrary code.

## Review before and after pushing

Use test-data builders for neutral data, and only create the entities the journey needs: guest specs use `createContact()`, while customer journeys use `createCustomer()`. Refer to `customer.email` and `testReturnUrl` directly instead of introducing identical aliases. Give each API operation its own descriptive `report.step`, with its response checks inside that step, followed by recorded-state verification. TypeScript rejects unused locals and parameters through `npm run check`. Keep scenario-specific values and assertions visible; do not hide the journey in a shared runner.

Read the final diff as a contributor seeing the framework for the first time:

- Can the complete API sequence, request data, response dependencies, and expectations be understood from the spec?
- Could the same behavior be written through a second public helper or hidden fixture sequence? Remove redundant routes; document genuinely different operations such as one GET versus bounded polling.
- Do all connectors inherit the scenario? Are unsupported cases visible and explained?
- Does each file stay within the boundaries above? Are ordinary scenario additions independent of framework internals?
- Can a mutation be retried, a failed result be treated as success, or a native HS connector path pass as UCS?
- Are response types supported by runtime validation, rather than unchecked casts? Are missing fields visible in failure reports?
- Are journey resources and transaction identifiers isolated per test while connector-variant setup is reused? Are request data and expected results stable?
- Does test discovery point to the actual spec, and does the report identify the failed operation and comparison?
- Does the final public diff contain only generic documentation and sandbox data, with no credentials or production values?

After a push, inspect the published diff and confirm it matches the validated commit. If it reveals another gap, fix it and repeat the relevant verification. Report remaining dependencies, including sandbox/network availability and HS database schema compatibility, without claiming universal determinism.
