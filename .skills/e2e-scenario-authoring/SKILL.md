---
name: e2e-scenario-authoring
description: >
  Design, implement, extend, or review merchant-journey Playwright E2E scenarios under
  tests/e2e in hyperswitch-prism. Use for new connector coverage, payment journeys,
  scenario assertions, connector exclusions or overrides, and Cypress coverage parity.
license: Apache-2.0
metadata:
  domain: connector-e2e-testing
  version: "1.0"
---

# Author E2E Merchant Journeys

Create a small set of rigorous merchant journeys, not a large collection of shallow API tests.

## Read before editing

Read these files completely:

1. `tests/e2e/AGENTS.md`
2. `tests/e2e/CONTRIBUTING.md`
3. `tests/e2e/CONNECTOR_OVERRIDES.md` when connector behavior differs
4. `tests/e2e/scenarios/payments/create-confirm/card/one-time/no3ds/automatic-capture-create-confirm.spec.ts` as the reference implementation
5. The nearest implemented scenario in the same resource and payment-method family

Inspect `tests/e2e/scenarios/catalog.ts`, the relevant request fixtures, operations, connector definition, HS API contract, UCS mapping, and official connector documentation before deciding expected behavior. Existing behavior is evidence, not automatically the correct contract.

## The scenario is a merchant journey

A scenario represents one merchant-visible business journey from its required setup to its meaningful outcome. It may make several API calls and contain several strict assertion groups.

Examples:

- Manual capture means create/confirm an authorization, verify `requires_capture`, capture it, then verify the terminal captured state. An authorization-only test does not prove the manual-capture journey.
- Connector-mandate recurring means establish the mandate, prove the mandate reference, use it for the recurring charge, then verify that charge. Do not split the setup and its intended use merely because they call different endpoints.
- Refund means create a successful payment, submit the refund, retrieve or synchronize it when required, and verify the terminal refund outcome.
- Void means create an uncaptured authorization, cancel it, and verify the final cancellation state.

Add another scenario only when the merchant behavior, state transition, integration path, or risk is materially different. Typical boundaries include guest versus customer-associated payment, automatic versus manual capture, No3DS versus 3DS, different recurring mechanisms, different wallet-decryption ownership, or a deliberate negative contract.

Do **not** create another scenario merely for:

- one more response field;
- one endpoint that is only a prerequisite for the same journey;
- one additional assertion group;
- a connector-specific status or request field;
- a cosmetic payload variant;
- a setup artifact that is never consumed or otherwise proven useful.

When the existing journey already exercises the behavior, strengthen that scenario's request and assertions instead.

## Coverage without combinatorial bloat

Cover distinct production behaviors, not every permutation of optional fields. Before adding a scenario, write down:

1. merchant intent;
2. setup and preconditions;
3. API sequence;
4. important intermediate state;
5. terminal outcome;
6. artifact passed between calls;
7. regression that this journey can detect;
8. why an existing scenario cannot own those checks.

If item 8 has no strong answer, extend an existing scenario.

A complete journey should assert every stable and relevant contract it already observes: request-field preservation, ownership, routing through UCS, status transitions, amounts, references, customer/mandate association, error absence, and terminal processor outcome. Select report-safe fields; never attach complete responses, authentication material, payment-method data, or runtime identifiers.

Do not weaken a shared scenario to match an existing connector bug. Keep the general contract correct. Fix the implementation, add a narrowly justified connector expectation only when the connector's documented behavior is genuinely different, or exclude unsupported coverage with a precise reason.

## Naming and folder taxonomy

Treat the scenario tree as a payment-domain taxonomy, not as storage chosen for one implementation. Derive names in this order:

1. HS public API/OpenAPI resource and operation;
2. HS and UCS domain types, statuses and flow names;
3. established payment terminology from scheme/EMVCo standards or official connector documentation;
4. the nearest existing scenario path.

Use connector documentation for connector behavior, not to rename a shared concept after one processor's proprietary term. Shared paths never contain a connector name, synthetic merchant name, ticket number or implementation class.

Build paths from broad contract to narrow behavior, using only applicable segments:

```text
<resource>/<operation>/<payment-method>/<merchant-use>/<mechanism>/<authentication>/<journey>.spec.ts
```

The current structure intentionally uses public operations for directories and merchant meaning for filenames. For example, `payments/cancel/full-void-authorized-payment.spec.ts` uses the HS cancel operation while describing the payment-domain void journey. `refunds/reverse/reverse-successful-refund-before-settlement.spec.ts` follows the refund-reversal API and business outcome.

Naming rules:

- Use lowercase kebab-case and existing canonical terms such as `no3ds`, `three-ds`, `connector-mandate`, `network-transaction-id`, `automatic-capture` and `manual-capture`.
- Prefer complete domain words over internal abbreviations. Use an abbreviation only when it is the established external term and define it in scenario metadata when its meaning is not obvious.
- Make the full path read as the journey's distinguishing behavior and outcome. Filenames should expose sequencing when it matters, such as `setup-mandate-then-recurring` or `create-then-confirm`.
- Name by behavior, not by the connector that first implements it, the helper used, or the current bug.
- A `.planned.ts` placeholder occupies the exact path its future `.spec.ts` will use. Do not create speculative folders without a documented merchant journey.
- Do not create two folder axes for synonyms. Preserve the established canonical term and explain API-versus-business wording when both are necessary.

Before introducing or renaming a folder, state in the PR which authoritative API type, documented payment concept, or materially different journey requires it and why the existing taxonomy cannot express it. Avoid naming churn when an existing name is accurate; rename misleading paths as a deliberate migration with catalog, imports, documentation and report expectations updated together.

## Keep the journey visible

The spec owns:

- call order;
- business choices such as capture, 3DS, mandate and customer behavior;
- values returned from one call and supplied to the next;
- intermediate and terminal assertions.

Operations perform one API call. Fixtures perform setup and cleanup. JSON request fixtures provide neutral reusable shapes. Test-data factories provide fresh synthetic values. Connector files contain only requirements, request overrides, expected-value differences and reasoned exclusions.

Keep framework implementation modules directly under `tests/e2e/framework/` and their unit tests under `tests/e2e/framework/__tests__/`. Merchant journeys belong only under `tests/e2e/scenarios/` as `.spec.ts`; do not mix framework unit tests with executable connector scenarios.

Do not hide a journey in a runner, fixture, operation, generic polling callback, placeholder interpolation or mutable shared state. A reviewer must understand the complete journey from the spec in seconds.

An ordinary new scenario must not require framework changes. Change framework code only for a genuinely new endpoint/resource, missing generic capability, or correctness defect. Discuss broad framework changes before implementing them.

## Cypress parity

Treat the suite as the successor to HS Cypress connector coverage, but improve its structure rather than copying it mechanically.

For the corresponding Cypress journey, inspect its fixture, command code, connector configuration, request mutations and assertions. Evaluate parity across the **fully resolved request and complete scenario**, not the size of one JSON fixture.

Every meaningful Cypress behavior must be one of:

- covered and asserted in the same journey;
- covered in a clearly named separate journey because it changes behavior;
- superseded by a current HS API field or stronger assertion;
- connector-specific and owned by an override/dedicated scenario;
- intentionally unsupported with an evidence-backed reason.

Do not copy stale timestamps, deprecated aliases, connector-specific metadata or contradictory fields into a generic request just to make it larger. Do not silently omit Cypress behavior either; record the reason in the scenario metadata, contributor documentation, or PR explanation as appropriate.

## Implementation workflow

1. Classify the request as an extension of an existing journey or a genuinely new journey.
2. Place and name it from the authoritative API/payment concepts and existing taxonomy. Justify any new folder axis.
3. Confirm the intended contract from HS types, UCS code, connector documentation and existing tests. Do not infer correctness only from the current sandbox response.
4. Reuse the closest neutral JSON request fixture. Keep scenario-defining patches visible at the call site.
5. Include all prerequisite calls needed to reach the merchant outcome and consume the artifacts they produce.
6. Add strict assertions at meaningful checkpoints and the terminal outcome. A pending state is not success unless that state is the documented purpose of the scenario.
7. Apply connector differences through stable call IDs and typed configuration. Never branch on connector names inside a shared spec.
8. Run `npm run check`, `npm run list`, and the affected real sandbox journey. Run the full connector suite when shared test data, operations, fixtures or framework behavior changed.
9. Review the published diff as a new testing-team contributor. Remove hidden behavior, duplicated journeys, unproven claims and unnecessary extension points.

## Final self-review

Do not finish until all answers are yes:

- Is this one complete merchant journey rather than an endpoint-level fragment?
- Could an existing journey own these checks without obscuring a material behavior difference?
- Are prerequisite artifacts actually consumed and verified?
- Are intermediate and terminal outcomes both strict?
- Are all stable request/response facts already available to the journey asserted where useful?
- Would a new connector inherit the shared contract by default?
- Are connector deviations visible, documented and data-only?
- Is the spec understandable without reading framework internals?
- Does its path use authoritative payment terminology and fit the existing broad-to-narrow taxonomy?
- Is every new folder axis justified by a materially different documented concept?
- Does the change preserve or explicitly account for relevant Cypress coverage?
- Are all values synthetic and all reports free of secrets and real identifiers?

