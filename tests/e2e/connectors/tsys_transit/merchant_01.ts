import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const tsysCard = {
  card_number: "4012000098765439",
  card_exp_month: "12",
  card_exp_year: "28",
  card_holder_name: "Test Customer",
  card_cvc: "999",
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  card: tsysCard,
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "TSYS Transit CVV2 verification failure card uses CVC 123.",
            patch: { payment_method_data: { card: { ...tsysCard, card_cvc: "123" } } },
          },
        },
      },
      expectations: {
        "decline-error-code": {
          reason: "TSYS Transit returns D2020 for CVV2 verification failure.",
          patch: { error_code: "D2020" },
        },
      },
    },
    "payments/04-retrieve/force-sync-authorized-payment": {
      requests: {
        createPayment: {
          "authorized-payment": {
            reason: "TSYS Transit requires its own sandbox card for authorization.",
            patch: { payment_method_data: { card: tsysCard } },
          },
        },
      },
    },
  },
  exclude: {
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason:
        "No sandbox card has been validated for frictionless 3DS on this connector.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge": {
      reason:
        "3DS challenge cards are marked TRIGGER_SKIP in the Cypress suite; browser challenge sandbox certification is deferred.",
    },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe using documented sandbox data.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      reason: "TSYS Transit maps the statement descriptor to a single charge descriptor and has no separate suffix mapping for this journey.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": {
      reason: "No validated sandbox card with a Payment Account Reference is configured.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring": {
      reason:
        "TSYS Transit does not return a connector_mandate_id; connector-mandate flows require connector agnostic MIT which is not covered by the standard scenario.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring": {
      reason:
        "TSYS Transit does not return a connector_mandate_id; connector-mandate flows require connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason:
        "TSYS Transit does not return a connector_mandate_id; connector-mandate flows require connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge": {
      reason:
        "TSYS Transit does not return a connector_mandate_id; single-use mandate flows require connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring": {
      reason:
        "NTI-based recurring sandbox certification is deferred for this connector.",
    },
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "Saved-card repeat CIT validation is owned by Adyen in this coverage change.",
    },
    "payments/02-capture/manual-capture-after-redirect-challenge": {
      reason: "Terminal manual capture after a browser challenge is not certified in this sandbox.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "Overcapture is not supported by TSYS Transit.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental authorization is not supported by TSYS Transit.",
    },
    "refunds/create/full-refund-after-partial-capture": {
      reason: "A completed full refund following partial capture is not certified in this sandbox.",
    },
    "refunds/sync/force-sync-card-refund": {
      reason: "The processor-backed card refund sync is not certified in this sandbox.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason:
        "The current TSYS Transit sandbox rejects immediate refund reversal as not allowed.",
    },
    "webhooks/payments/payment-status-update": {
      reason:
        "No signed sandbox payment webhook replay profile has been validated for this connector.",
    },
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring": {
      reason: "Zero-amount PMID-based recurring sandbox certification is deferred for this connector.",
    },
  },
});
