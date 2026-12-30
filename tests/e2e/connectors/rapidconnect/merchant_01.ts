import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

// Visa test card, also sent on refunds.
const card = {
  card_number: "4111111111111111",
  card_exp_month: "12",
  card_exp_year: "2030",
  card_holder_name: "Test Customer",
  card_cvc: "123",
} as const;

const refundWithCard = {
  reason:
    "A Rapid Connect refund is a standalone credit that needs the card, and HS does not save the card of a one-time payment.",
  patch: { payment_method_data: { card } },
} as const;

const threeDsNotSupported = {
  reason: "The Rapid Connect integration in UCS rejects 3DS card payments.",
} as const;

const noConnectorMandate = {
  reason:
    "Rapid Connect returns no connector mandate ID; recurring payments use the network transaction ID.",
} as const;

const noStatusInquiry = {
  reason:
    "Rapid Connect has no status inquiry, so UCS implements neither payment sync nor refund sync.",
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  card,
  exclude: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      reason: "No card or amount is known to trigger a decline on Rapid Connect staging.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      reason:
        "UCS takes the Rapid Connect merchant descriptor from the connector account, not from the payment.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": {
      reason: "The UCS Rapid Connect mapping leaves Payment Account Reference unset.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge":
      threeDsNotSupported,
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication":
      threeDsNotSupported,
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm":
      threeDsNotSupported,
    "payments/02-capture/manual-capture-after-redirect-challenge": threeDsNotSupported,
    "payments/04-retrieve/force-sync-payment": threeDsNotSupported,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      noConnectorMandate,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring":
      noConnectorMandate,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring":
      noConnectorMandate,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge":
      noConnectorMandate,
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring": {
      reason:
        "Without a connector mandate, HS needs connector-agnostic MIT enabled on the profile, and the shared merchant setup does not enable it.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "Capturing above the authorized amount has not been validated on Rapid Connect staging.",
    },
    "payments/04-retrieve/force-sync-authorized-payment": noStatusInquiry,
    "refunds/sync/force-sync-card-refund": noStatusInquiry,
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "UCS does not implement incremental authorization for Rapid Connect.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "UCS does not implement refund reversal for Rapid Connect.",
    },
    "webhooks/payments/payment-status-update": {
      reason: "Rapid Connect does not send webhooks.",
    },
  },
  overrides: {
    "refunds/create/full-refund-captured-payment": {
      requests: { createRefund: { "full-refund": refundWithCard } },
    },
    "refunds/create/full-refund-after-manual-capture": {
      requests: { createRefund: { "full-refund": refundWithCard } },
    },
    "refunds/create/full-refund-after-partial-capture": {
      requests: { createRefund: { "card-refund": refundWithCard } },
    },
    "refunds/create/partial-refund-after-capture": {
      requests: {
        createRefund: {
          "partial-refund": refundWithCard,
          "remaining-refund": refundWithCard,
        },
      },
    },
  },
});
