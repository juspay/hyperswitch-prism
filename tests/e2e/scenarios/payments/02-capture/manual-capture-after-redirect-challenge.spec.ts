import { expect } from "@playwright/test";
import { completeThreeDsChallenge, expectMerchantReturn } from "../../../framework/browser/three-ds/challenge.js";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createBrowserInfo, createCard, testReturnUrl } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Fully capture a separately confirmed card payment after a 3DS challenge",
  description: "Create and confirm a 3DS card payment separately, complete the challenge, and fully capture the authorization.",
  verifies: "Verify authorization, full capture and retrieval, and the recorded UCS attempt.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test(scenario.title, async ({
  connector, customer, merchant, payments, databaseEvidence, report, page,
}) => {
  const captureAmount = 6000;
  const challenge = connector.threeDsChallenge;
  if (!challenge?.card) throw new Error("Configure a sandbox 3DS challenge card");
  const browserInfo = createBrowserInfo();

  const payment = await report.step("Create the 3DS card payment", async () => {
    const response = await payments.createPayment("initial-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      confirm: false,
      authentication_type: "three_ds",
      capture_method: "manual",
      payment_method_data: { card: createCard({ ...connector.card, ...challenge.card }) },
      customer_id: customer.id,
      billing: { address: createAddress(), email: customer.email },
      shipping: { address: createAddress({ line1: "2" }), email: customer.email },
      browser_info: browserInfo,
    }));
    expect(response.status).toBe("requires_confirmation");
    return response;
  });
  const confirmed = await report.step("Confirm the payment separately", () =>
    payments.confirmPayment("confirm-payment", payment.payment_id, {
      profile_id: merchant.profileId,
      browser_info: browserInfo,
      return_url: testReturnUrl,
    }),
  );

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
    await expectMerchantReturn(page, testReturnUrl);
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
    status: "succeeded",
    amount: 6000,
    amount_received: captureAmount,
    amount_capturable: 0,
    currency: "USD",
    connector: connector.id,
  };
  await report.step("Capture the authorization", async () => {
    const response = await payments.capturePayment("capture-payment", payment.payment_id, request("payments/capture.json", {
      amount_to_capture: captureAmount,
    }));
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
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
