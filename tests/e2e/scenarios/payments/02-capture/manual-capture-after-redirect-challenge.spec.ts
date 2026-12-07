import { expect } from "@playwright/test";
import { completeThreeDsChallenge } from "../../../framework/browser/three-ds/challenge.js";
import { test } from "../../../framework/fixtures.js";
import { createAddress, createBrowserInfo, createCard, testReturnUrl } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Manually capture a card payment after a 3DS redirect challenge",
  description: "Authorize with inline or separate confirmation, complete the browser challenge, and capture all or part of the authorization.",
  verifies: "Verify the authorization, captured amount, payment status on retrieval, and recorded UCS outcome.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });
test.skip(
  ({ connector }) => !connector.threeDsChallenge?.card,
  "The sandbox has no configured browser challenge card",
);
test.skip(
  ({ connector }) => !connector.sandboxCardChecks?.synchronousCapture,
  "This journey verifies a completed capture during the request",
);

for (const confirmation of ["combined", "separate"] as const) {
  for (const captureAmount of [6000, 2000]) {
    const separate = confirmation === "separate";
    const full = captureAmount === 6000;
    test(`3DS manual ${full ? "full" : "partial"} capture, ${confirmation} confirmation`, async ({
      connector, customer, merchant, payments, databaseEvidence, report, page,
    }) => {
      const challenge = connector.threeDsChallenge;
      if (!challenge?.card) throw new Error("Configure a sandbox 3DS challenge card");
      const browserInfo = createBrowserInfo();

      const payment = await report.step("Create the 3DS card payment", async () => {
        const response = await payments.createPayment("initial-payment", {
          profile_id: merchant.profileId,
          amount: 6000,
          currency: "USD",
          confirm: !separate,
          authentication_type: "three_ds",
          capture_method: "manual",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: { card: createCard({ ...connector.card, ...challenge.card }) },
          customer_id: customer.id,
          billing: { address: createAddress(), email: customer.email },
          shipping: { address: createAddress({ line1: "2" }), email: customer.email },
          browser_info: browserInfo,
          return_url: testReturnUrl,
        });
        expect(response.status).toBe(separate ? "requires_confirmation" : "requires_customer_action");
        return response;
      });
      const confirmed = separate
        ? await report.step("Confirm the payment separately", () =>
            payments.confirmPayment("confirm-payment", payment.payment_id, {
              profile_id: merchant.profileId, browser_info: browserInfo, return_url: testReturnUrl,
            }),
          )
        : payment;

      await report.step("Complete the browser 3DS challenge", async () => {
        expect(confirmed).toMatchObject({
          payment_id: payment.payment_id,
          status: "requires_customer_action",
          amount: 6000,
          currency: "USD",
          connector: connector.id,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          merchant_connector_id: merchant.merchantConnectorId,
          customer_id: customer.id,
          authentication_type: "three_ds",
          capture_method: "manual",
        });
        const action = confirmed.next_action;
        if (typeof action !== "object" || action === null || !("redirect_to_url" in action) ||
            typeof action.redirect_to_url !== "string" || !action.redirect_to_url) {
          throw new Error("Expected a 3DS browser redirect URL");
        }
        expect(action).toMatchObject({ type: "redirect_to_url" });
        await page.goto(action.redirect_to_url);
        await completeThreeDsChallenge(page, challenge);
        await page.waitForURL(url => url.origin === new URL(testReturnUrl).origin, { timeout: 90_000 });
      });

      await report.step("Retrieve the authenticated authorization", async () => {
        const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        expect(response).toMatchObject({
          payment_id: payment.payment_id,
          status: "requires_capture",
          amount_capturable: 6000,
          amount_received: null,
        });
      });
      const capturedFields = {
        payment_id: payment.payment_id,
        status: full ? "succeeded" : "partially_captured",
        amount: 6000,
        amount_received: captureAmount,
        amount_capturable: 0,
        currency: "USD",
        connector: connector.id,
      };
      await report.step("Capture the authorization", async () => {
        const response = await payments.capturePayment("capture-payment", payment.payment_id, {
          amount_to_capture: captureAmount,
        });
        expect(response).toMatchObject({
          ...capturedFields, error_code: null, error_message: null,
        });
      });
      await report.step("Retrieve the captured payment", async () => {
        const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        expect(response).toMatchObject(capturedFields);
      });
      await report.check("Recorded capture outcome", {
        actual: await databaseEvidence.readPayment(payment.payment_id),
        expected: {
          gateway: "unified_connector_service",
          attemptStatus: full ? "charged" : "partial_charged",
          connectorTransactionIdPresent: true,
          customerRecordExists: true,
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    });
  }
}
