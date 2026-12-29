import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const asynchronousCapture = {
  expectations: {
    "capture-fields": {
      reason:
        "Worldpay acknowledges a capture request and reports the captured state later",
      patch: {
        status: "processing",
        amount_capturable: 6000,
        amount_received: null,
      },
    },
    "capture-recorded-outcome": {
      reason:
        "An acknowledged Worldpay capture is recorded as capture_initiated until the order reports it",
      patch: { attemptStatus: "capture_initiated" },
    },
  },
} as const;

const tokenisationNotEnabled = {
  reason:
    "The sandbox merchant code is not enabled for tokenisation, so Worldpay refuses the mandate setup.",
} as const;

const threeDsCredentialsMissing = {
  reason:
    "The sandbox credential entry has no 3DS issuer id, organizational unit id and JWT MAC key in its connector metadata.",
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  // Visa credit sandbox test card; the cardholder name selects the sandbox outcome.
  card: {
    card_number: "4444333322221111",
  },
  exclude: {
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge":
      threeDsCredentialsMissing,
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication":
      threeDsCredentialsMissing,
    "payments/02-capture/manual-capture-after-redirect-challenge":
      threeDsCredentialsMissing,
    "payments/04-retrieve/force-sync-payment": threeDsCredentialsMissing,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring":
      tokenisationNotEnabled,
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      reason: "No validated billing descriptor mapping is configured for this sandbox.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": {
      reason: "No validated sandbox card with a Payment Account Reference is configured.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason:
        "Worldpay acknowledges a capture request before it validates the amount, so the acknowledgement does not show an accepted overcapture.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental authorization is not implemented for this connector.",
    },
    "refunds/create/full-refund-after-manual-capture": {
      reason:
        "Worldpay capture is asynchronous and this journey requires a terminal capture before refunding.",
    },
    "refunds/create/full-refund-after-partial-capture": {
      reason:
        "Worldpay partial capture is asynchronous and this journey requires a terminal capture before refunding.",
    },
    "refunds/sync/force-sync-card-refund": {
      reason:
        "The sandbox reports a refund as completed only after several minutes, beyond this journey's polling window.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Worldpay does not expose the HS refund-reversal operation.",
    },
    "webhooks/payments/payment-status-update": {
      reason:
        "Worldpay order notifications are not signed, and no replay profile exists for them.",
    },
  },
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "The Worldpay sandbox refuses a payment whose cardholder name is REFUSED.",
            patch: {
              payment_method_data: { card: { card_holder_name: "REFUSED" } },
            },
          },
        },
      },
      expectations: {
        "decline-error-code": {
          reason: "HS returns Worldpay's ISO 8583 return code 5 for this sandbox refusal.",
          patch: { error_code: "5" },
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
            "Worldpay acknowledges a partial capture request and reports the captured state later",
          patch: {
            status: "processing",
            amount_capturable: 6000,
            amount_received: null,
          },
        },
        "partial-capture-recorded-outcome": {
          reason:
            "The active attempt is recorded as capture_initiated until the Worldpay order reports the capture",
          patch: { attemptStatus: "capture_initiated" },
        },
      },
    },
    "payments/03-cancel/full-void-authorized-payment": {
      expectations: {
        "cancellation-fields": {
          reason:
            "Worldpay acknowledges a cancellation request and reports the cancelled state later",
          patch: { status: "processing" },
        },
        "cancellation-recorded-outcome": {
          reason:
            "An acknowledged Worldpay cancellation is recorded as void_initiated until the order reports it",
          patch: { attemptStatus: "void_initiated" },
        },
      },
    },
    "refunds/create/full-refund-captured-payment": {
      expectations: {
        "refund-submission-fields": {
          reason:
            "Worldpay acknowledges a refund request and reports the refunded state later",
          patch: { status: "pending" },
        },
        "refund-recorded-outcome": {
          reason:
            "The acknowledged Worldpay refund remains pending until the order reports it",
          patch: { status: "pending" },
        },
      },
    },
    "refunds/create/partial-refund-after-capture": {
      expectations: {
        "partial-refund-submission-fields": {
          reason:
            "Worldpay acknowledges a partial refund request and reports the refunded state later",
          patch: { status: "pending" },
        },
        "remaining-refund-status": {
          reason: "Worldpay acknowledges a refund request and reports the refunded state later.",
          patch: { status: "pending" },
        },
        "partial-refund-recorded-outcome": {
          reason:
            "The acknowledged Worldpay partial refund remains pending until the order reports it",
          patch: { status: "pending" },
        },
      },
    },
  },
});
