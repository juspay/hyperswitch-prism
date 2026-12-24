import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioOverrides } from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

// Ilixium sandbox test card — non-3DS (verified)
const ilixiumCard = {
  card_number: "9000100111111117",
  card_exp_month: "06",
  card_exp_year: "28",
  card_holder_name: "John Doe",
  card_cvc: "111",
} as const;

// Ilixium requires customer date_of_birth on every payment (VA8 without it).
const ilixiumDob = { customer: { date_of_birth: "1990-01-01" } };

function withDob(requestKey: string): ScenarioOverrides {
  return {
    requests: {
      createPayment: {
        [requestKey]: {
          reason: "Ilixium requires customer.date_of_birth on every payment request.",
          patch: ilixiumDob,
        },
      },
    },
  };
}

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  card: ilixiumCard,
  baseAmount: 1000,
  currency: "USD",
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      withDob("initial-payment"),
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm":
      withDob("initial-payment"),
    "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm": {
      requests: {
        createPayment: {
          "initial-payment": {
            reason: "Ilixium requires customer.date_of_birth on every payment request.",
            patch: ilixiumDob,
          },
        },
      },
      expectations: {
        "customer-and-order-details": {
          reason: "DOB override causes HS to create a customer object instead of null.",
          patch: {
            customer: {
              id: null, name: null, email: null,
              phone: null, phone_country_code: null,
              customer_document_details: null,
            },
          },
        },
      },
    },
    "payments/02-capture/partial-capture-authorized-payment":
      withDob("partial-capture-authorization"),
    "payments/03-cancel/full-void-authorized-payment":
      withDob("initial-payment"),
  },
  exclude: {
    // ── Auto-capture: Ilixium creds only support manual capture ──
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-confirm": {
      reason: "Ilixium sandbox credentials only support manual capture; auto-capture returns ACCESS_DENIED (error code 4).",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-then-confirm": {
      reason: "Ilixium sandbox credentials only support manual capture; auto-capture returns ACCESS_DENIED.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      reason: "Ilixium sandbox credentials only support manual capture; the decline scenario uses auto-capture.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/guest-automatic-capture-create-confirm": {
      reason: "Ilixium sandbox credentials only support manual capture; auto-capture returns ACCESS_DENIED.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      reason: "Ilixium sandbox credentials only support manual capture.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": {
      reason: "Ilixium sandbox credentials only support manual capture.",
    },
    "refunds/create/full-refund-captured-payment": {
      reason: "Ilixium sandbox credentials only support manual capture; this scenario uses auto-capture.",
    },
    "refunds/create/partial-refund-after-capture": {
      reason: "Ilixium sandbox credentials only support manual capture; this scenario uses auto-capture.",
    },
    "refunds/create/full-refund-after-partial-capture": {
      reason: "Ilixium sandbox credentials only support manual capture; this scenario uses auto-capture.",
    },
    "refunds/create/full-refund-after-manual-capture": {
      reason: "Ilixium refund returns HTTP 400 'Missing required param: payment_method_type'; refund flow for Ilixium through UCS may not be fully implemented.",
    },
    // ── 3DS ──
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason: "No validated 3DS frictionless sandbox card for Ilixium.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge": {
      reason: "3DS challenge with auto-capture returns ACCESS_DENIED.",
    },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe.",
    },
    "payments/04-retrieve/force-sync-payment": {
      reason: "Force-sync requires a 3DS challenge card; Ilixium 3DS auto-capture returns ACCESS_DENIED.",
    },
    // ── Mandates / recurring: not implemented ──
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring": {
      reason: "Ilixium does not implement repeat_payment flow.",
    },
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "Ilixium does not implement repeat_payment flow; saved-card confirm returns HTTP 501.",
    },
    // ── Other ──
    "payments/02-capture/manual-capture-after-redirect-challenge": {
      reason: "3DS challenge returns ACCESS_DENIED.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "Overcapture is not supported by Ilixium.",
    },
    "payments/04-retrieve/force-sync-authorized-payment": {
      reason: "Force-sync for authorized payments is not certified on Ilixium sandbox.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental authorization is not supported by Ilixium.",
    },
    "refunds/sync/force-sync-card-refund": {
      reason: "Refund sync is not certified on Ilixium sandbox.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund reversal is not supported by Ilixium.",
    },
    "webhooks/payments/payment-status-update": {
      reason: "No signed sandbox webhook replay profile for Ilixium.",
    },
  },
});
