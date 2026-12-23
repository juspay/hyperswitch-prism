import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  exclude: {
    "wallet/apple-pay/pre-decrypted-automatic-capture-create-confirm": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-automatic-capture-with-billing": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-automatic-capture-without-billing": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-refund-after-capture": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-cit-setup-then-mit-recurring": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },

    "wallet/apple-pay/pre-decrypted-manual-capture-then-capture": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-partial-capture": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-void-before-capture": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-partial-refund": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/apple-pay/pre-decrypted-create-then-confirm": {
      reason: "Apple Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-automatic-capture-create-confirm": {
      reason: "The sandbox variant does not have a provisioned Google Pay device-token test payload or wallet account configuration.",
    },
    "wallet/google-pay/pre-decrypted-automatic-capture-with-billing": {
      reason:
        "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-automatic-capture-without-billing": {
      reason:
        "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-refund-after-capture": {
      reason:
        "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-cit-setup-then-mit-recurring": {
      reason:
        "Google Pay sandbox device-token payload not validated for this connector.",
    },

    "wallet/google-pay/pre-decrypted-manual-capture-then-capture": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-partial-capture": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-void-before-capture": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-partial-refund": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-create-then-confirm": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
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
    "refunds/sync/force-sync-card-refund": { reason: "The processor-backed card refund sync is not certified in this sandbox." },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe using documented sandbox data.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund-reversal validation is owned by TSYS Transit in this coverage change.",
    },
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "Saved-card repeat CIT validation is owned by Adyen in this coverage change.",
    },
    "refunds/create/partial-refund-after-capture": {
      reason: "Partial-refund validation is owned by Adyen in this coverage change.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental-authorization validation is owned by Adyen in this coverage change.",
    },
    "payments/02-capture/overcapture-authorized-payment": { reason: "Overcapture validation is owned by Adyen in this coverage change." },
    "payments/02-capture/partial-capture-authorized-payment": { reason: "Partial-capture validation is owned by Adyen in this coverage change." },
    "payments/03-cancel/full-void-authorized-payment": {
      reason:
        "Sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge":
      {
        reason:
          "Completed browser 3DS sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate manual-capture recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring":
      {
        reason:
          "Connector-mandate zero-amount recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring":
      {
        reason:
          "Card-with-NTI recurring sandbox certification is deferred to its follow-up coverage change.",
      },
    "payments/04-retrieve/force-sync-payment": {
      reason:
        "3DS PSync sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "refunds/create/full-refund-captured-payment": {
      reason:
        "Sandbox certification for this connector is deferred to its follow-up coverage change.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-create-then-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/one-time/no3ds/guest-automatic-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
    "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm":
      {
        reason:
          "Sandbox certification for this connector is deferred to its follow-up coverage change.",
      },
  },
  overrides: {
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
