import { cardCreditConnectorAccount, connectorFromFile } from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

const threeDsCard = {
  card_number: "4000002500003155",
  card_exp_month: "10",
  card_exp_year: "50",
  card_cvc: "737",
  card_holder_name: "morino",
} as const;

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  webhookReplay: "stripe-payment-intent",
  threeDsFrictionlessCard: { card_number: "4000000032200000" },
  card: {
    card_number: "378282246310005",
    card_exp_month: "10",
    card_exp_year: "50",
    card_cvc: "737",
    card_holder_name: "morino",
  },
  threeDsChallenge: {
    kind: "click-approval",
    card: threeDsCard,
    frameSelectors: ['iframe[src*="/three-ds-2-challenge-"]', "iframe"],
    approvalSelector: "#test-source-authorize-3ds",
  },
  sandboxCardChecks: {
    synchronousCapture: true,
    synchronousRefund: true,
    refundSync: true,
    decline: {
      card: {
        card_number: "4000000000000002",
        card_exp_month: "01",
        card_exp_year: "35",
        card_holder_name: "joseph Doe",
        card_cvc: "123",
      },
      errorCode: "card_declined",
    },
    billingDescriptor: {
      auditNameField: "statement_descriptor",
      auditSuffixField: "statement_descriptor_suffix",
    },
    paymentAccountReferenceCards: {
      Visa: { card_number: "4242424242424242" },
      Amex: { card_number: "378282246310005" },
    },
  },
  overrides: {
    "payments/retrieve/force-sync-payment": {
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
    "payments/create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "The Stripe sandbox returns HTTP 400 in the saved-card repeat CIT journey. Stripe certification is deferred.",
    },
    "payments/capture/overcapture-authorized-payment": {
      reason: "The current Stripe sandbox setup rejects capture above the authorization with HTTP 422.",
    },
    "payments/incremental-authorization/increase-authorized-amount": {
      reason: "Stripe reports that the sandbox account is ineligible for the requested card features.",
    },
    "payments/create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "The current sandbox stack rejects the zero-amount mandate setup request with HTTP 400 in both capture modes.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "Refund reversal returns HTTP 500 through the current Stripe sandbox stack.",
    },
  },
  credentialEntry: "connector_1",
});
