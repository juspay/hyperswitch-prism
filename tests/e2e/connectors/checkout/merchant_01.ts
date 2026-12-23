import { cardCreditConnectorAccount, connectorFromFile } from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

// Checkout.com sandbox capture and void are asynchronous: the API accepts the
// request but the terminal status arrives only after a webhook or polling delay.
const asynchronousCapture = {
  expectations: {
    "capture-fields": {
      reason:
        "Checkout.com accepts capture asynchronously and returns processing before webhook completion",
      patch: {
        status: "processing",
        amount_capturable: 6000,
        amount_received: null,
      },
    },
    "capture-recorded-outcome": {
      reason:
        "An accepted Checkout.com capture leaves the active attempt pending until asynchronous completion",
      patch: { attemptStatus: "pending" },
    },
  },
} as const;

// https://www.checkout.com/docs/testing/test-cards
const threeDsCard = {
  card_number: "372688581899681",
  card_exp_month: "12",
  card_exp_year: "30",
  card_cvc: "1000",
} as const;

const billingDescriptor = { name: "Juspay", city: "San Francisco" };

const pendingRefundSubmission = {
  reason: "Checkout acknowledges refund submission before the refund action is approved.",
  patch: { status: "pending" },
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: {
    paymentMethodsEnabled: [
      ...cardCreditConnectorAccount.paymentMethodsEnabled,
      {
        payment_method: "wallet",
        payment_method_types: [{ payment_method_type: "google_pay" }],
      },
    ],
  },
  card: { card_number: "4242424242424242" },
  // https://www.checkout.com/docs/testing/test-cards — 3DS challenge card
  threeDsChallenge: {
    kind: "submit-form",
    card: threeDsCard,
    // Checkout.com sandbox ACS challenge renders inside a single iframe
    frameSelectors: ["iframe"],
    fields: [{ selector: 'input[id="password"]', value: "Checkout1!" }],
    submitSelector: "#txtButton",
  },
  sandboxCardFixtures: {
    billingDescriptor: {
      auditFields: {
        name: { path: ["billing_descriptor", "name"], presenceOnly: true },
        city: { path: ["billing_descriptor", "city"], presenceOnly: true },
      },
    },
  },
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      requests: {
        createPayment: {
          "descriptor-payment": {
            reason: "Checkout expects the descriptor name and city instead of a statement suffix.",
            omit: [["billing_descriptor"]],
            patch: { billing_descriptor: billingDescriptor },
          },
        },
      },
      expectations: {
        "billing-descriptor-fields": {
          reason: "Checkout preserves the supplied name and city in the billing descriptor.",
          patch: { fields: Object.entries(billingDescriptor) },
        },
      },
    },
    "refunds/sync/force-sync-card-refund": {
      expectations: { "refund-submission-fields": pendingRefundSubmission },
    },
    "refunds/create/full-refund-captured-payment": {
      expectations: { "refund-submission-fields": pendingRefundSubmission },
    },
    "refunds/create/partial-refund-after-capture": {
      expectations: {
        "partial-refund-submission-fields": pendingRefundSubmission,
        "remaining-refund-status": pendingRefundSubmission,
      },
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "Checkout.com sandbox decline card triggers an issuer block.",
            patch: {
              payment_method_data: {
                card: {
                  card_number: "4276038578596818",
                  card_exp_month: "03",
                  card_exp_year: "30",
                  card_cvc: "737",
                },
              },
            },
          },
        },
      },
      expectations: {
        "decline-error-code": {
          reason: "HS returns Checkout.com's 2005C code for this sandbox refusal.",
          patch: { error_code: "2005C" },
        },
      },
    },
    "payments/04-retrieve/force-sync-payment": {
      requests: {
        createPayment: {
          "payment-for-sync": {
            reason: "Checkout.com requires its 3DS challenge card to leave a payment awaiting authentication.",
            patch: { payment_method_data: { card: threeDsCard } },
          },
        },
      },
    },
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      asynchronousCapture,
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm":
      asynchronousCapture,
    "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm":
      asynchronousCapture,
    "payments/02-capture/partial-capture-authorized-payment": {
      expectations: {
        "partial-capture-fields": {
          reason:
            "Checkout.com accepts a partial capture asynchronously and completes it after webhook delivery",
          patch: {
            status: "processing",
            amount_capturable: 6000,
            amount_received: null,
          },
        },
        "partial-capture-recorded-outcome": {
          reason:
            "The active attempt remains pending until Checkout.com reports capture completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "payments/03-cancel/full-void-authorized-payment": {
      expectations: {
        "cancellation-fields": {
          reason:
            "Checkout.com accepts cancellation asynchronously before webhook completion",
          patch: { status: "processing" },
        },
        "cancellation-recorded-outcome": {
          reason:
            "An accepted Checkout.com cancellation leaves the active attempt pending until asynchronous completion",
          patch: { attemptStatus: "pending" },
        },
      },
    },
    "refunds/create/full-refund-after-partial-capture": {
      expectations: {
        "refund-submission-fields": pendingRefundSubmission,
        "partial-capture-fields": {
          reason: "Checkout.com accepts partial capture asynchronously before webhook completion",
          patch: { status: "processing", amount_received: null },
        },
      },
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      {
        expectations: {
          "setup-capture-fields": {
            reason:
              "Checkout.com accepts manual capture asynchronously and completes it after webhook delivery",
            patch: {
              status: "processing",
              amount_capturable: 6000,
              amount_received: null,
            },
          },
          "setup-capture-recorded-outcome": {
            reason:
              "Checkout.com manual capture remains pending until the asynchronous completion webhook",
            patch: { attemptStatus: "pending" },
          },
        },
      },
  },
  exclude: {
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "Checkout.com auto-captures zero-amount mandates regardless of capture_method; the shared spec expects requires_capture for manual and validates both cases in one scenario.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason: "No validated frictionless 3DS sandbox card is configured for Checkout.com.",
    },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "The shared external 3DS proof is Stripe sandbox data. This Checkout sandbox has no validated external authentication result, including an ECI and cryptogram, for this journey.",
    },
    "payments/02-capture/manual-capture-after-redirect-challenge": {
      reason: "Checkout.com capture is asynchronous and returns processing; the shared spec expects terminal succeeded without an overridable check.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "Checkout.com sandbox rejects capture above the authorization amount with an error.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental authorization is not supported by the Checkout.com sandbox in this configuration.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund reversal is not supported by Checkout.com in this sandbox configuration.",
    },
    "webhooks/payments/payment-status-update": {
      reason: "Checkout.com webhook signing configuration is not set up in this sandbox.",
    },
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
  },
});
