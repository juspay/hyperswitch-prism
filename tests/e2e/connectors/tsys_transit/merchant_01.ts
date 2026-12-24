import {
  cardCreditConnectorAccount,
  connectorFromFile,
} from "../../framework/connector.js";
import type { ScenarioOverrides } from "../../framework/connector.js";
import type { CardData } from "../../framework/connector.js";
import type { ScenarioId } from "../../scenarios/catalog.js";

// TSYS Transit sandbox test cards — spread across scenarios to avoid D0008
// "Possible Duplicate Request" deduplication (same card + amount in a window).
const visaCard = {
  card_number: "4012000098765439",
  card_exp_month: "12",
  card_exp_year: "28",
  card_holder_name: "Test Customer",
  card_cvc: "999",
} as const;

const mastercardCard = {
  card_number: "5146315000000055",
  card_exp_month: "12",
  card_exp_year: "28",
  card_holder_name: "Test Customer",
  card_cvc: "998",
} as const;

const amexCard = {
  card_number: "371449635392376",
  card_exp_month: "12",
  card_exp_year: "28",
  card_holder_name: "Test Customer",
  card_cvc: "9997",
} as const;

function withCard(requestKey: string, card: Partial<CardData>): ScenarioOverrides {
  return {
    requests: {
      createPayment: {
        [requestKey]: {
          reason: "Use a distinct TSYS Transit sandbox card to avoid D0008 deduplication.",
          patch: { payment_method_data: { card } },
        },
      },
    },
  };
}

export default connectorFromFile<ScenarioId>(import.meta.url, {
  baseConnectorAccount: cardCreditConnectorAccount,
  card: visaCard,
  connectorAgnosticMit: true,
  overrides: {
    // ── Group 1: Visa (default card) ──
    // automatic-capture-create-confirm — uses default Visa, no override needed
    // automatic-capture-create-then-confirm — uses default Visa, no override needed

    // ── Group 2: Mastercard ──
    "payments/01-create-confirm/card/one-time/no3ds/guest-automatic-capture-create-confirm":
      withCard("initial-payment", mastercardCard),

    // ── Group 3: Amex ──
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-confirm":
      withCard("initial-payment", amexCard),
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-declined-card": {
      requests: {
        createPayment: {
          "declined-payment": {
            reason: "TSYS Transit CVV2 verification failure uses Amex card with wrong CVC.",
            patch: { payment_method_data: { card: { ...amexCard, card_cvc: "123" } } },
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

    // ── Capture/void: use Visa with unique amounts to avoid D0008 collision ──
    "payments/02-capture/partial-capture-authorized-payment": {
      requests: {
        createPayment: {
          "partial-capture-authorization": {
            reason: "Use unique amount (6100) with Visa to avoid D0008 dedup with auto-capture (6000).",
            patch: { amount: 6100 },
          },
        },
      },
      expectations: {
        "partial-capture-authorization-fields": {
          reason: "Match the overridden amount.",
          patch: { amount: 6100, amount_capturable: 6100 },
        },
        "partial-capture-fields": {
          reason: "Match the overridden amount.",
          patch: { amount: 6100 },
        },
      },
    },
    "payments/03-cancel/full-void-authorized-payment": {
      requests: {
        createPayment: {
          "initial-payment": {
            reason: "Use unique amount (6200) with Visa to avoid D0008 dedup.",
            patch: { amount: 6200 },
          },
        },
      },
      expectations: {
        "authorization-fields": {
          reason: "Match the overridden amount.",
          patch: { amount: 6200, amount_capturable: 6200 },
        },
        "cancellation-fields": {
          reason: "Match the overridden amount.",
          patch: { amount: 6200 },
        },
      },
    },


    // ── Refunds: spread across all 3 cards ──
    "refunds/create/full-refund-captured-payment":
      withCard("initial-payment", amexCard),
    "refunds/create/full-refund-after-manual-capture":
      withCard("manual-capture-payment", visaCard),
    "refunds/create/partial-refund-after-capture":
      withCard("partial-refund-payment", mastercardCard),

  },
  exclude: {
    // ── 3DS / external auth ──
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-frictionless-authentication": {
      reason: "No sandbox card has been validated for frictionless 3DS on this connector.",
    },
    "payments/01-create-confirm/card/one-time/three-ds/automatic-capture-create-confirm-with-redirect-challenge": {
      reason: "3DS challenge cards are marked TRIGGER_SKIP in the Cypress suite; browser challenge sandbox certification is deferred.",
    },
    "payments/01-create-confirm/card/one-time/external-three-ds/automatic-capture-create-confirm": {
      reason: "External 3DS validation is owned by Stripe using documented sandbox data.",
    },
    "payments/04-retrieve/force-sync-payment": {
      reason: "Force-sync requires a 3DS challenge card to leave a payment pending; no validated TSYS Transit 3DS challenge card is available.",
    },
    // ── Force-sync ──
    "payments/04-retrieve/force-sync-authorized-payment": {
      reason: "TSYS Transit sandbox returns D7000 'Record(s) Not Found'; PSync is not supported for authorized payments.",
    },
    // ── D0008 sandbox collision: only 3 test cards available ──
    "payments/01-create-confirm/card/one-time/no3ds/guest-manual-capture-create-confirm": {
      reason: "TSYS Transit sandbox D0008 deduplication; Mastercard already used by guest-automatic-capture.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm": {
      reason: "TSYS Transit sandbox D0008 deduplication; Amex already used by manual-capture-create-confirm.",
    },
    "payments/01-create-confirm/card/repeat-cit/no3ds/saved-card-create-confirm": {
      reason: "TSYS Transit sandbox D0008 deduplication; passes individually but all 3 test cards exhausted by earlier scenarios.",
    },
    // ── Billing descriptor / PAR ──
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-billing-descriptor": {
      reason: "TSYS Transit maps the statement descriptor to a single charge descriptor and has no separate suffix mapping.",
    },
    "payments/01-create-confirm/card/one-time/no3ds/automatic-capture-with-payment-account-reference": {
      reason: "No validated sandbox card with a Payment Account Reference is configured.",
    },
    // ── Mandates: TSYS lacks connector_mandate_id ──
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-setup-mandate-then-recurring": {
      reason: "TSYS Transit does not return a connector_mandate_id; requires connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/nonzero-amount-manual-capture-setup-mandate-then-recurring": {
      reason: "TSYS Transit does not return a connector_mandate_id; requires connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/zero-amount-setup-mandate-then-recurring": {
      reason: "TSYS Transit does not return a connector_mandate_id; requires connector agnostic MIT.",
    },
    "payments/01-create-confirm/card/recurring/connector-mandate/no3ds/single-use-setup-then-off-session-charge": {
      reason: "TSYS Transit returns HTTP 400 for single-use connector mandates; requires connector-agnostic MIT with PMID-based mandates instead.",
    },
    "payments/01-create-confirm/card/recurring/network-transaction-id/no3ds/setup-mandate-then-recurring": {
      reason: "NTI-based recurring sandbox certification is deferred for this connector.",
    },
    "payments/01-create-confirm/card/recurring/payment-method-id/no3ds/zero-amount-setup-then-recurring": {
      reason: "TSYS Transit returns HTTP 400 for zero-amount PMID setup; the sandbox does not support zero-amount PaymentIntents.",
    },
    // ── Capture variants ──
    "payments/02-capture/manual-capture-after-redirect-challenge": {
      reason: "Terminal manual capture after a browser challenge is not certified in this sandbox.",
    },
    "payments/02-capture/overcapture-authorized-payment": {
      reason: "Overcapture is not supported by TSYS Transit.",
    },
    "payments/05-incremental-authorization/increase-authorized-amount": {
      reason: "Incremental authorization is not supported by TSYS Transit.",
    },
    // ── Refund edge cases ──
    "refunds/create/full-refund-after-partial-capture": {
      reason: "A completed full refund following partial capture is not certified in this sandbox.",
    },
    "refunds/sync/force-sync-card-refund": {
      reason: "The processor-backed card refund sync is not certified in this sandbox.",
    },
    "refunds/reverse/reverse-successful-refund-before-settlement": {
      reason: "The current TSYS Transit sandbox rejects immediate refund reversal as not allowed.",
    },
    // ── Webhooks ──
    "webhooks/payments/payment-status-update": {
      reason: "No signed sandbox payment webhook replay profile has been validated for this connector.",
    },
  },
});
