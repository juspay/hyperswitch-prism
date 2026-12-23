import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const asynchronousCapture = {
  expectations: {
    "capture-fields": {
      reason:
        "Adyen accepts capture asynchronously and returns processing before webhook completion",
      patch: {
        status: "processing",
        amount_capturable: 6000,
        amount_received: null,
      },
    },
    "capture-recorded-outcome": {
      reason:
        "An accepted Adyen capture leaves the active attempt pending until asynchronous completion",
      patch: { attemptStatus: "pending" },
    },
  },
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  // US Visa Credit from https://docs.adyen.com/development-resources/test-cards-and-credentials/test-card-numbers
  card: {
    card_number: "4151500000000008",
    card_exp_month: "03",
    card_exp_year: "30",
    card_cvc: "737",
  },
  threeDsChallenge: {
    // https://docs.adyen.com/development-resources/testing/3d-secure-2-authentication/
    kind: "submit-form",
    card: {
      card_number: "4917610000000000",
      card_exp_month: "03",
      card_exp_year: "30",
      card_holder_name: "Test Customer",
      card_cvc: "737",
    },
    frameSelectors: ["iframe:visible", "iframe:visible"],
    fields: [{ selector: 'input[type="password"]', value: "password" }],
    submitSelector: "#buttonSubmit",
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
      reason:
        "The Adyen sandbox declined the available Google Pay device-token payload with an expiry error. This variant has no validated replacement payload.",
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
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": { reason: "No validated sandbox refusal trigger and processor error code are configured." },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": { reason: "No validated billing descriptor mapping is configured for this sandbox." },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": { reason: "No validated sandbox card with a Payment Account Reference is configured." },
    "payments/02-capture/manual-capture-after-redirect-challenge": { reason: "Adyen manual capture is asynchronous and the terminal webhook is not available in this sandbox journey." },
    "refunds/create/full-refund-after-partial-capture": { reason: "Adyen partial capture is asynchronous and this journey requires a terminal capture before refunding." },
    "refunds/sync/force-sync-card-refund": { reason: "The processor-backed card refund sync is not certified in this sandbox." },
    "webhooks/payments/payment-status-update": {
      reason: "Adyen signed replay requires its own sandbox webhook signing configuration and event profile.",
    },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe using documented sandbox data.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason:
        "Adyen does not expose the HS refund-reversal operation; TSYS Transit owns this connector-backed certification.",
    },
    "payments/04-retrieve/force-sync-payment": {
      reason:
        "Adyen PSync requires customer-returned redirect encoded_data; an unfinished 3DS payment is rejected by UCS pre-flight without calling Adyen.",
    },
  },
  overrides: {
    "payments/05-incremental-authorization/increase-authorized-amount": {
      expectations: {
        "incremental-authorization-capture-fields": {
          reason:
            "Adyen accepts capture asynchronously after the authorization adjustment",
          patch: {
            status: "processing",
            amount_capturable: 8000,
            amount_received: null,
          },
        },
        "incremental-authorization-recorded-outcome": {
          reason:
            "The adjusted Adyen capture remains pending until asynchronous completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "payments/02-capture/partial-capture-authorized-payment": {
      expectations: {
        "partial-capture-fields": {
          reason:
            "Adyen accepts a partial capture asynchronously and completes it after webhook delivery",
          patch: {
            status: "processing",
            amount_capturable: 6000,
            amount_received: null,
          },
        },
        "partial-capture-recorded-outcome": {
          reason:
            "The active attempt remains pending until Adyen reports capture completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "payments/02-capture/overcapture-authorized-payment": {
      expectations: {
        "overcapture-fields": {
          reason:
            "Adyen accepts overcapture asynchronously and completes it after webhook delivery",
          patch: {
            status: "processing",
            amount_capturable: 6000,
            amount_received: null,
          },
        },
        "overcapture-recorded-outcome": {
          reason:
            "The active attempt remains pending until Adyen reports overcapture completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "payments/03-cancel/full-void-authorized-payment": {
      expectations: {
        "cancellation-fields": {
          reason:
            "Adyen accepts cancellation asynchronously before webhook completion",
          patch: { status: "processing" },
        },
        "cancellation-recorded-outcome": {
          reason:
            "An accepted Adyen cancellation leaves the active attempt pending until asynchronous completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      asynchronousCapture,
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm":
      asynchronousCapture,
    "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm":
      asynchronousCapture,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      {
        expectations: {
          "setup-capture-fields": {
            reason:
              "Adyen accepts manual capture asynchronously and completes it after webhook delivery",
            patch: {
              status: "processing",
              amount_capturable: 6000,
              amount_received: null,
            },
          },
          "setup-capture-recorded-outcome": {
            reason:
              "Adyen manual capture remains pending until the asynchronous completion webhook",
            patch: { attemptStatus: "pending" },
          },
        },
      },
    "refunds/create/full-refund-captured-payment": {
      expectations: {
        "refund-submission-fields": {
          reason:
            "Adyen accepts refunds asynchronously before refund synchronization or webhook completion",
          patch: { status: "pending" },
        },
        "refund-recorded-outcome": {
          reason:
            "The accepted Adyen refund remains pending until asynchronous webhook completion",
          patch: { status: "pending" },
        },
      },
    },
    "refunds/create/partial-refund-after-capture": {
      requests: {
        createRefund: {
          "partial-refund": {
            reason:
              "Adyen accepts only its documented refund-reason enumeration",
            patch: { reason: "CUSTOMER REQUEST" },
          },
        },
      },
      expectations: {
        "partial-refund-submission-fields": {
          reason:
            "Adyen accepts partial refunds asynchronously before webhook completion",
          patch: { status: "pending" },
        },
        "remaining-refund-status": {
          reason: "Adyen accepts a refund asynchronously before webhook completion.",
          patch: { status: "pending" },
        },
        "partial-refund-recorded-outcome": {
          reason:
            "The accepted Adyen partial refund remains pending until asynchronous completion",
          patch: { status: "pending" },
        },
      },
    },
  },
});
