import { createScenarioResolver } from "../framework/scenario.js";

/** Canonical IDs only. Each executable spec owns its metadata and setup requirements. */
export const scenarioIds = [
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card",
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor",
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference",
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-confirm",
  "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-then-confirm",
  "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm",
  "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm",
  "payments/01-create-confirm/card/one-time/no3ds/guest-automatic-capture-create-confirm",
  "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm",
  "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge",
  "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication",
  "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm",
  "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring",
  "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring",
  "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring",
  "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring",
  "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge",
  "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring",
  "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm",
  "payments/02-capture/manual-capture-after-redirect-challenge",
  "payments/02-capture/overcapture-authorized-payment",
  "payments/02-capture/partial-capture-authorized-payment",
  "payments/03-cancel/full-void-authorized-payment",
  "payments/04-retrieve/force-sync-payment",
  "payments/04-retrieve/force-sync-authorized-payment",
  "payments/05-incremental-authorization/increase-authorized-amount",
  "refunds/create/full-refund-after-partial-capture",
  "refunds/create/full-refund-captured-payment",
  "refunds/create/full-refund-after-manual-capture",
  "refunds/create/partial-refund-after-capture",
  "refunds/reverse/reverse-successful-refund-before-settlement",
  "refunds/sync/force-sync-card-refund",
  "webhooks/payments/payment-status-update",
] as const;

export type ScenarioId = (typeof scenarioIds)[number];

/** Binds spec declarations to the typed inventory and their physical paths. */
export const scenarioFromFile = createScenarioResolver(scenarioIds);
