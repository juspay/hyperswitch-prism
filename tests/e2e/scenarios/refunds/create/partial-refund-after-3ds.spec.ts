import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { completeThreeDsChallenge, expectMerchantReturn } from "../../../framework/browser/three-ds/challenge.js";
import { createAddress, createBrowserInfo, createCard, testReturnUrl } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Partially refund a card payment after a 3DS challenge",
  description: "Complete a browser 3DS challenge, capture automatically, and submit a partial refund.",
  verifies: "Verify the authenticated capture, the exact refund amount, the recorded refund reference, and the correlated UCS refund call when available.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test(scenario.title, async ({ connector, customer, merchant, payments, refunds, databaseEvidence, report, page }) => {
  const challenge = connector.threeDsChallenge;
  if (!challenge?.card) throw new Error("Configure a sandbox browser challenge card");
  const payment = await report.step("Confirm the 3DS card payment", async () => {
    const response = await payments.createPayment("refund-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard({ ...connector.card, ...challenge.card }) },
      billing: { address: createAddress(), email: customer.email },
      browser_info: createBrowserInfo(),
      return_url: testReturnUrl,
    }));
    expect(response).toMatchObject({
      status: "requires_customer_action", customer_id: customer.id,
      next_action: { type: "redirect_to_url" },
    });
    return response;
  });
  await report.step("Complete the browser 3DS challenge", async () => {
    const action = payment.next_action;
    if (typeof action !== "object" || action === null || !("redirect_to_url" in action) ||
        typeof action.redirect_to_url !== "string" || !action.redirect_to_url) {
      throw new Error("Expected a 3DS browser redirect URL");
    }
    await page.goto(action.redirect_to_url);
    await completeThreeDsChallenge(page, challenge);
    await expectMerchantReturn(page, testReturnUrl);
  });
  await report.step("Retrieve the captured payment", async () => {
    const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
    expect(response).toMatchObject({
      status: "succeeded", amount_received: 6000, amount_capturable: 0,
    });
  });
  await report.check("Recorded capture outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: { gateway: "unified_connector_service", attemptStatus: "charged" },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));

  const refunded = await report.step("Refund 1000 minor units", async () => {
    const response = await refunds.createRefund("card-refund", request("refunds/create.json", {
      payment_id: payment.payment_id, amount: 1000,
    }));
    expect(response).toMatchObject({
      payment_id: payment.payment_id, amount: 1000, currency: "USD", status: "succeeded",
    });
    return response;
  });
  await report.checkUcs("UCS submitted the refund", { method: "POST", path: "/refunds", flow: "Refund" },
    { found: true }, ({ actual, expected }) => expect(actual).toEqual(expected));
  await report.check("Recorded partial refund", {
    actual: await databaseEvidence.readRefund(refunded.refund_id, payment.payment_id),
    expected: { status: "success", connectorRefundIdPresent: true, paymentIdMatches: true },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
