import { expect } from "@playwright/test";
import { test } from "../../../../../framework/fixtures.js";
import { completeThreeDsChallenge } from "../../../../../framework/browser/three-ds/challenge.js";
import { scenarioFromFile } from "../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  testReturnUrl,
} from "../../../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Confirm and capture a card payment",
  description:
    "Confirm a sandbox card with or without browser 3DS, then verify automatic or manual capture and applicable shipping totals.",
  verifies:
    "Verify confirmation, authentication, captured amounts, shipping totals, payment identity and ownership, and the recorded UCS gateway.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [{
        payment_method: "card",
        payment_method_types: [{ payment_method_type: "credit" }],
      }],
    },
  },
});

test.use({ scenario });

type CardVariant = {
  title: string;
  threeDs: boolean;
  separate: boolean;
  manual: boolean;
  captureAmount: number;
  shippingCost: number;
};

const variants: CardVariant[] = [
  { title: "No3DS automatic, combined confirmation", threeDs: false, separate: false, manual: false, captureAmount: 6000, shippingCost: 0 },
  { title: "No3DS automatic, separate confirmation", threeDs: false, separate: true, manual: false, captureAmount: 6000, shippingCost: 0 },
  { title: "No3DS automatic with shipping cost", threeDs: false, separate: true, manual: false, captureAmount: 6050, shippingCost: 50 },
  { title: "No3DS manual full capture, combined confirmation", threeDs: false, separate: false, manual: true, captureAmount: 6000, shippingCost: 0 },
  { title: "No3DS manual full capture, separate confirmation", threeDs: false, separate: true, manual: true, captureAmount: 6000, shippingCost: 0 },
  { title: "No3DS manual partial capture, combined confirmation", threeDs: false, separate: false, manual: true, captureAmount: 2000, shippingCost: 0 },
  { title: "No3DS manual partial capture, separate confirmation", threeDs: false, separate: true, manual: true, captureAmount: 2000, shippingCost: 0 },
  { title: "3DS automatic, combined confirmation", threeDs: true, separate: false, manual: false, captureAmount: 6000, shippingCost: 0 },
  { title: "3DS automatic, separate confirmation", threeDs: true, separate: true, manual: false, captureAmount: 6000, shippingCost: 0 },
  { title: "3DS manual full capture, combined confirmation", threeDs: true, separate: false, manual: true, captureAmount: 6000, shippingCost: 0 },
  { title: "3DS manual full capture, separate confirmation", threeDs: true, separate: true, manual: true, captureAmount: 6000, shippingCost: 0 },
  { title: "3DS manual partial capture, combined confirmation", threeDs: true, separate: false, manual: true, captureAmount: 2000, shippingCost: 0 },
  { title: "3DS manual partial capture, separate confirmation", threeDs: true, separate: true, manual: true, captureAmount: 2000, shippingCost: 0 },
];

for (const variant of variants) {
  test.describe(() => {
    test.skip(
      ({ connector }) => variant.threeDs && !connector.threeDsChallenge?.card,
      "The sandbox has no configured browser challenge card",
    );
    test.skip(
      ({ connector }) => variant.manual && !connector.sandboxCardChecks?.synchronousCapture,
      "This journey verifies a completed capture during the request",
    );
    test(variant.title, async ({ connector, customer, merchant, payments, databaseEvidence, report, page }) => {
      const browserInfo = createBrowserInfo();
      const authenticationType = variant.threeDs ? "three_ds" : "no_three_ds";
      const captureMethod = variant.manual ? "manual" : "automatic";
      const finalStatus = variant.manual && variant.captureAmount < 6000
        ? "partially_captured" : "succeeded";
      const created = await report.step("Create the card payment", async () => {
        const response = await payments.createPayment("initial-payment", {
          profile_id: merchant.profileId,
          amount: 6000,
          currency: "USD",
          ...(variant.shippingCost ? { shipping_cost: variant.shippingCost } : {}),
          confirm: !variant.separate,
          authentication_type: authenticationType,
          capture_method: captureMethod,
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: {
            card: createCard({ ...connector.card, ...(variant.threeDs ? connector.threeDsChallenge?.card : {}) }),
          },
          customer_id: customer.id,
          billing: { address: createAddress(), email: customer.email },
          shipping: { address: createAddress({ line1: "2" }), email: customer.email },
          browser_info: browserInfo,
          return_url: testReturnUrl,
        });
        if (variant.separate) {
          await report.check("Unconfirmed payment", {
            actual: { status: response.status, amount: response.amount, currency: response.currency },
            expected: { status: "requires_confirmation", amount: 6000, currency: "USD" },
          }, ({ actual, expected }) => expect(actual).toEqual(expected));
        }
        return response;
      });

      const confirmed = variant.separate
        ? await report.step("Confirm the payment separately", () => payments.confirmPayment(
            "confirm-payment", created.payment_id,
            { profile_id: merchant.profileId, browser_info: browserInfo, return_url: testReturnUrl },
          ))
        : created;

      await report.step("Verify confirmation", async () => {
        const fields = {
          payment_id: created.payment_id,
          status: variant.threeDs ? "requires_customer_action" : variant.manual ? "requires_capture" : "succeeded",
          amount: 6000,
          currency: "USD",
          connector: connector.id,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          merchant_connector_id: merchant.merchantConnectorId,
          customer_id: customer.id,
          authentication_type: authenticationType,
          capture_method: captureMethod,
          error_code: null,
          error_message: null,
          ...(variant.shippingCost ? {
            shipping_cost: 50, net_amount: 6050, amount_received: 6050,
          } : {}),
        };
        await report.check("Confirmation outcome", {
          actual: select(confirmed, Object.keys(fields)), expected: fields,
        }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
      });

      if (variant.threeDs) {
        const challenge = connector.threeDsChallenge;
        if (!challenge || !connector.threeDsChallenge?.card) {
          throw new Error("Configure a sandbox 3DS card and browser challenge");
        }
        const action = confirmed.next_action;
        if (action === null || typeof action !== "object" || Array.isArray(action) ||
            !("redirect_to_url" in action) || typeof action.redirect_to_url !== "string") {
          throw new Error("3DS confirmation must contain a browser redirect URL");
        }
        const redirectUrl = action.redirect_to_url;
        await report.check("3DS redirect action", {
          actual: { type: "type" in action ? action.type : undefined, redirectPresent: redirectUrl.length > 0 },
          expected: { type: "redirect_to_url", redirectPresent: true },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
        await report.step("Complete browser 3DS authentication", async () => {
          await page.goto(redirectUrl);
          await completeThreeDsChallenge(page, challenge);
          await page.waitForURL(url => url.origin === new URL(testReturnUrl).origin, { timeout: 90_000 });
        });
      }

      await report.step("Retrieve the payment after confirmation or authentication", async () => {
        const response = await payments.retrievePayment(confirmed.payment_id, { force_sync: false });
        const fields = {
          payment_id: created.payment_id,
          status: variant.manual ? "requires_capture" : "succeeded",
          amount: 6000,
          currency: "USD",
          amount_capturable: variant.manual ? 6000 : 0,
          amount_received: variant.manual ? null : variant.captureAmount,
          connector: connector.id,
          ...(variant.shippingCost ? { shipping_cost: 50, net_amount: 6050 } : {}),
        };
        await report.check("Retrieved confirmed payment", {
          actual: select(response, Object.keys(fields)), expected: fields,
        }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
      });

      if (variant.manual) {
        await report.step("Capture the full or partial authorization", async () => {
          const response = await payments.capturePayment("capture-payment", confirmed.payment_id, {
            amount_to_capture: variant.captureAmount,
          });
          const fields = {
            payment_id: created.payment_id, status: finalStatus, amount: 6000, currency: "USD",
            amount_received: variant.captureAmount, amount_capturable: 0,
            connector: connector.id, error_code: null, error_message: null,
          };
          await report.check("Capture outcome", {
            actual: select(response, Object.keys(fields)), expected: fields,
          }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
        });
        await report.step("Retrieve the captured payment", async () => {
          const response = await payments.retrievePayment(confirmed.payment_id, { force_sync: false });
          const fields = {
            payment_id: created.payment_id, status: finalStatus, amount: 6000, currency: "USD",
            amount_received: variant.captureAmount, amount_capturable: 0, connector: connector.id,
          };
          await report.check("Retrieved capture", {
            actual: select(response, Object.keys(fields)), expected: fields,
          }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
        });
      }

      await report.step("Verify the recorded UCS payment", async () => {
        const recorded = await databaseEvidence.readPayment(confirmed.payment_id);
        await report.check("Recorded payment outcome", {
          actual: recorded,
          expected: {
            gateway: "unified_connector_service",
            attemptStatus: finalStatus === "partially_captured" ? "partial_charged" : "charged",
            connectorTransactionIdPresent: true,
            customerRecordExists: true,
          },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
      });

    });
  });
}

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map(field => [field, response[field]]));
}
