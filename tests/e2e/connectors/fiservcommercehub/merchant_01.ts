import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const mandateCard = { card_number: "4000000000001091" };

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  card: {
    card_exp_month: "12",
    card_exp_year: "2030",
    card_cvc: "123",
  },
  exclude: {
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "Commerce Hub rejects automatic zero-amount inline confirmation without explicit setup_mandate; the payment-method-ID journey exercises account verification.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason:
        "No sandbox card has been validated for frictionless 3DS on this connector.",
    },
    "webhooks/payments/payment-status-update": {
      reason:
        "No signed sandbox payment webhook replay profile has been validated for this connector.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": { reason: "No validated sandbox refusal trigger and processor error code are configured." },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": { reason: "No validated billing descriptor mapping is configured for this sandbox." },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": { reason: "No validated sandbox card with a Payment Account Reference is configured." },
    "payments/02-capture/manual-capture-after-redirect-challenge": { reason: "Terminal manual capture after a browser challenge is not certified in this sandbox." },
    "refunds/create/full-refund-after-partial-capture": { reason: "A completed full refund following partial capture is not certified in this sandbox." },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe using documented sandbox data.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund-reversal validation is owned by TSYS Transit in this coverage change.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental-authorization validation is owned by Adyen in this coverage change.",
    },
    "payments/02-capture/overcapture-authorized-payment": { reason: "Overcapture validation is owned by Adyen in this coverage change." },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge":
      {
        reason:
          "The Cypress certification cases have no verified issuer challenge or return to the merchant.",
      },
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring":
      {
        reason:
          "Card-with-NTI recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/04-retrieve/force-sync-payment": {
      reason:
        "No unfinished 3DS payment with a verified redirect is available for this sync journey.",
    },
  },
  overrides: {
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      requests: {
        createPayment: {
          "repeat-payment-intent": {
            reason: "The saved payment token identifies the card at confirmation.",
            omit: [["payment_method"], ["payment_method_type"]],
          },
        },
      },
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge": {
      requests: {
        createPayment: {
          "single-use-mandate-setup": {
            reason: "Commerce Hub certification uses a dedicated Visa test card for CIT and MIT.",
            patch: { payment_method_data: { card: mandateCard } },
          },
        },
      },
    },
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring": {
      requests: {
        confirmPayment: {
          "confirm-mandate-setup": {
            reason: "Commerce Hub certification uses a dedicated Visa test card for CIT and MIT.",
            patch: { payment_method_data: { card: mandateCard } },
          },
        },
      },
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring": {
      requests: {
        createPayment: {
          "mandate-setup": {
            reason: "Commerce Hub certification uses a dedicated Visa test card for CIT and MIT.",
            patch: { payment_method_data: { card: mandateCard } },
          },
        },
      },
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring": {
      requests: {
        createPayment: {
          "mandate-setup": {
            reason: "Commerce Hub certification uses a dedicated Visa test card for CIT and MIT.",
            patch: { payment_method_data: { card: mandateCard } },
          },
        },
      },
    },
    "payments/03-cancel/full-void-authorized-payment": {
      requests: {
        cancelPayment: {
          "full-void": {
            reason: "The Commerce Hub Cypress certification case submits the VOID reason.",
            patch: { cancellation_reason: "VOID" },
          },
        },
      },
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-confirm":
      {
        requests: {
          createPayment: {
            "initial-payment": {
              reason:
                "Fiserv Commerce Hub maps merchant invoice metadata into its transaction details",
              patch: {
                metadata: {
                  merchant_invoice_id: "synthetic-01",
                },
              },
            },
          },
        },
        expectations: {
          "confirmation-fields": {
            reason:
              "The HS response preserves the synthetic merchant invoice metadata",
            patch: {
              metadata: {
                merchant_invoice_id: "synthetic-01",
              },
            },
          },
        },
      },
  },
});
