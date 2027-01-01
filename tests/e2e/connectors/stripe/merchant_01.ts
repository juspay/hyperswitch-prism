import { cardCreditConnectorAccount, connectorFromFile } from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const threeDsCard = {
  card_number: "4000002500003155",
  card_exp_month: "10",
  card_exp_year: "50",
  card_cvc: "737",
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: {
    paymentMethodsEnabled: [
      ...cardCreditConnectorAccount.paymentMethodsEnabled,
      {
        payment_method: "wallet",
        payment_method_types: [
          { payment_method_type: "apple_pay" },
          { payment_method_type: "google_pay" },
        ],
      },
    ],
  },
  webhookReplay: "stripe-payment-intent",
  threeDsFrictionlessCard: { card_number: "4000000032200000" },
  // https://docs.stripe.com/testing#cards
  card: { card_number: "4242424242424242" },
  threeDsChallenge: {
    kind: "click-approval",
    card: threeDsCard,
    frameSelectors: ['iframe[src*="/three-ds-2-challenge-"]', "iframe"],
    approvalSelector: "#test-source-authorize-3ds",
  },
  sandboxCardFixtures: {
    billingDescriptor: {
      auditFields: {
        statement_descriptor: { path: ["statement_descriptor"] },
        statement_descriptor_suffix: { path: ["statement_descriptor_suffix"] },
      },
    },
  },
  overrides: {
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "Stripe's sandbox decline card triggers a generic issuer refusal.",
            patch: { payment_method_data: { card: { card_number: "4000000000000002" } } },
          },
        },
      },
      expectations: {
        "decline-error-code": {
          reason: "HS returns Stripe's card_declined code for this sandbox refusal.",
          patch: { error_code: "card_declined" },
        },
      },
    },
    "payments/04-retrieve/force-sync-payment": {
      requests: {
        createPayment: {
          "payment-for-sync": {
            reason: "Stripe requires its challenge card to leave a payment awaiting 3DS authentication.",
            patch: { payment_method_data: { card: threeDsCard } },
          },
        },
      },
    },
  },
  exclude: {
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "The Stripe sandbox returns HTTP 400 in the saved-card repeat CIT journey. Stripe certification is deferred.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "The current Stripe sandbox setup rejects capture above the authorization with HTTP 422.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Stripe reports that the sandbox account is ineligible for the requested card features.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "The current sandbox stack rejects the zero-amount mandate setup request with HTTP 400 in both capture modes.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund reversal returns HTTP 500 through the current Stripe sandbox stack.",
    },
  },
  credentialEntry: "connector_1",
});
