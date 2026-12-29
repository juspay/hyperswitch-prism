import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Fully refund a partially captured card payment",
  description: "Authorize 6000 minor units, capture 2000, wait for the capture to settle, then create a refund without specifying an amount.",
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

test(scenario.title, async ({ connector, customer, merchant, payments, refunds, databaseEvidence, report, expected }) => {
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

  const captureResponse = await report.step("Capture 2000 minor units", async () => {
    const response = await payments.capturePayment("capture-before-refund", payment.payment_id,
      request("payments/capture.json", { amount_to_capture: 2000 }),
    );
    const expectedCapture = expected("partial-capture-fields", {
      status: "partially_captured",
      amount_received: 2000,
    });
    await report.check("Partial capture response", {
      actual: { status: response.status, amount_received: response.amount_received },
      expected: expectedCapture,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  // Connectors with asynchronous capture (e.g. Checkout.com) return
  // "processing" immediately. Poll until the capture settles so the
  // refund is accepted by HS.
  if (captureResponse.status === "processing") {
    await report.step("Wait for the partial capture to settle", async () => {
      await expect.poll(
        async () => {
          const r = await payments.retrievePayment(payment.payment_id, { force_sync: true });
          return r.status;
        },
        { message: "Partial capture did not settle within the timeout", timeout: 30_000, intervals: [2_000] },
      ).toBe("partially_captured");
    });
    await report.checkUcs(
      "UCS synchronized the partial capture",
      { method: "GET", path: `/payments/${payment.payment_id}`, flow: "Psync" },
      { found: true },
      ({ actual, expected }) => expect(actual).toEqual(expected),
    );
  }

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
    const expectedRefund = expected("refund-submission-fields", {
      payment_id: payment.payment_id, amount: 2000, currency: "USD", status: "succeeded",
    });
    await report.check("Refund submission", {
      actual: {
        payment_id: response.payment_id, amount: response.amount,
        currency: response.currency, status: response.status,
      },
      expected: expectedRefund,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  if (refunded.status === "pending") {
    await report.step("Verify the refund completes", async () => {
      await expect.poll(
        async () => {
          const response = await refunds.retrieveRefund(refunded.refund_id, { force_sync: true });
          return {
            status: response.status,
            sameRefund: response.refund_id === refunded.refund_id,
            samePayment: response.payment_id === payment.payment_id,
            amount: response.amount,
          };
        },
        { timeout: 30_000, intervals: [2_000] },
      ).toEqual({ status: "succeeded", sameRefund: true, samePayment: true, amount: 2000 });
    });
  }

  await report.checkUcs("UCS submitted the refund", { method: "POST", path: "/refunds", flow: "Refund" },
    { found: true }, ({ actual, expected }) => expect(actual).toEqual(expected));
  await report.check("Recorded full refund", {
    actual: await databaseEvidence.readRefund(refunded.refund_id, payment.payment_id),
    expected: { status: "success", connectorRefundIdPresent: true, paymentIdMatches: true },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
