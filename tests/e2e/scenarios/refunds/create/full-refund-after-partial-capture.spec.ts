import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Fully refund a partially captured card payment",
  description: "Authorize 6000 minor units, capture 2000, then create a refund without specifying an amount.",
  verifies: "Verify the full refund uses the captured amount and corroborate the recorded refund and UCS call when available.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test(scenario.title, async ({ connector, customer, merchant, payments, refunds, databaseEvidence, report }) => {
  const payment = await report.step("Authorize the card payment", async () => {
    const response = await payments.createPayment("refund-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "manual",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    expect(response).toMatchObject({
      status: "requires_capture", amount: 6000, amount_capturable: 6000,
      customer_id: customer.id,
    });
    return response;
  });
  await report.step("Capture 2000 minor units", async () => {
    const response = await payments.capturePayment("capture-before-refund", payment.payment_id,
      request("payments/capture.json", { amount_to_capture: 2000 }),
    );
    expect(response).toMatchObject({ status: "partially_captured", amount_received: 2000 });
  });
  await report.step("Retrieve the partially captured payment", async () => {
    const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
    expect(response).toMatchObject({
      status: "partially_captured", amount: 6000, amount_received: 2000, amount_capturable: 0,
    });
  });
  await report.check("Recorded capture outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: { gateway: "unified_connector_service", attemptStatus: "partial_charged" },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));

  const refunded = await report.step("Refund the entire captured amount by default", async () => {
    // Omit amount so HS derives the refund from the captured balance.
    const response = await refunds.createRefund("card-refund", request("refunds/create.json", {
      payment_id: payment.payment_id,
    }));
    expect(response).toMatchObject({
      payment_id: payment.payment_id, amount: 2000, currency: "USD", status: "succeeded",
    });
    return response;
  });
  await report.checkUcs("UCS submitted the refund", { method: "POST", path: "/refunds", flow: "Refund" },
    { found: true }, ({ actual, expected }) => expect(actual).toEqual(expected));
  await report.check("Recorded full refund", {
    actual: await databaseEvidence.readRefund(refunded.refund_id, payment.payment_id),
    expected: { status: "success", connectorRefundIdPresent: true, paymentIdMatches: true },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
