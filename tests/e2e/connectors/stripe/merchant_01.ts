import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  webhookReplay: "stripe-payment-intent",
  // https://docs.stripe.com/testing#regulatory-cards
  threeDsFrictionlessCard: { card_number: "4000000032200000" },
  threeDsChallenge: {
    // https://docs.stripe.com/testing#regulatory-cards
    kind: "click-approval",
    card: { card_number: "4000008400000027" },
    frameSelectors: ["iframe:visible", "iframe:visible"],
    approvalSelector: "#test-source-authorize-3ds",
  },
  exclude: {
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund-reversal validation is owned by TSYS Transit in this coverage change.",
    },
    "payments/create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "Saved-card repeat CIT validation is owned by Adyen in this coverage change.",
    },
    "refunds/create/partial-refund-after-capture": {
      reason: "Partial-refund validation is owned by Adyen in this coverage change.",
    },
    "payments/incremental-authorization/increase-authorized-amount": {
      reason: "Incremental-authorization validation is owned by Adyen in this coverage change.",
    },
    "payments/capture/overcapture-authorized-payment": { reason: "Overcapture validation is owned by Adyen in this coverage change." },
    "payments/capture/partial-capture-authorized-payment": { reason: "Partial-capture validation is owned by Adyen in this coverage change." },
    "payments/cancel/full-void-authorized-payment": {
      reason:
        "Sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "payments/create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate manual-capture recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate zero-amount recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring":
      {
        reason:
          "Card-with-NTI recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/retrieve/force-sync-payment": {
      reason:
        "3DS PSync sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "refunds/create/full-refund-captured-payment": {
      reason:
        "Sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "payments/create-confirm/card/one-time/no3ds/automatic-capture-create-then-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/one-time/no3ds/guest-automatic-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
  },
  credentialEntry: "connector_1",
});
