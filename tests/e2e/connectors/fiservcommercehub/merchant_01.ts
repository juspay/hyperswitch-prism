import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const mandateCard = { card_number: "4000000000001091" };

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  // Sandbox Visa from https://isvportal.fiserv.com/docs/articles/test-card-numbers
  card: {
    card_number: "4242424242424242",
    card_exp_month: "12",
    card_exp_year: "2030",
    card_cvc: "123",
  },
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
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-automatic-capture-with-billing": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-automatic-capture-without-billing": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-refund-after-capture": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
    },
    "wallet/google-pay/pre-decrypted-cit-setup-then-mit-recurring": {
      reason: "Google Pay sandbox device-token payload not validated for this connector.",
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
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "Commerce Hub certification approved the shared synthetic payload. Acceptance of authentication from an external provider remains unverified.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason: "The deployed HS router sends the authorization before running Commerce Hub pre-authentication. UCS rejects the missing authentication_data with IR_07.",
    },
    "payments/04-retrieve/force-sync-payment": {
      reason: "Native 3DS confirmation returns IR_07 before an unfinished payment is available to synchronize.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "Commerce Hub rejects automatic zero-amount inline confirmation without explicit setup_mandate; the payment-method-ID journey exercises account verification.",
    },
    "webhooks/payments/payment-status-update": {
      reason:
        "UCS parses Commerce Hub notifications, but its webhook source verification does not validate them.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": { reason: "The UCS Commerce Hub charge request does not forward the HS billing descriptor fields." },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": { reason: "The UCS Commerce Hub authorization mapping leaves Payment Account Reference unset." },
    "payments/02-capture/manual-capture-after-redirect-challenge": { reason: "This capture requires a completed native 3DS challenge. The current sandbox rejects native confirmation." },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "UCS marks Commerce Hub VoidPostRefund as unimplemented.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge":
      {
        reason:
          "Native 3DS confirmation is rejected in the current sandbox before an issuer challenge can be exercised.",
      },
  },
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "Fiserv's published Visa test card triggers a refusal in Commerce Hub certification.",
            patch: { payment_method_data: { card: { card_number: "4867094332104873" } } },
          },
        },
      },
      expectations: {
        "decline-error-code": {
          reason: "Commerce Hub certification returns response code 041 for this card.",
          patch: { error_code: "041" },
        },
      },
    },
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
