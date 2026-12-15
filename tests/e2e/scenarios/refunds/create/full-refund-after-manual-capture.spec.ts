import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Fully refund a manually captured card payment",
  description: "Authorize a No3DS card payment, capture the full amount, wait for the capture to settle, and submit a full refund.",
  verifies: "Verify the authorization, capture settlement, refund amount and status, and recorded refund relationship.",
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
  connector, customer, merchant, payments, refunds, databaseEvidence, report, expected,
}) => {
  const payment = await report.step("Authorize a manual-capture card payment", async () => {
    const response = await payments.createPayment("manual-capture-payment", request("payments/card-payment.json", {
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

  const captureResponse = await report.step("Capture the full authorized amount", async () => {
    const response = await payments.capturePayment("full-capture", payment.payment_id,
      request("payments/capture.json", { amount_to_capture: 6000 }),
    );
    const expectedCapture = expected("capture-fields", {
      status: "succeeded",
      amount: 6000,
      amount_received: 6000,
      amount_capturable: 0,
      connector: connector.id,
    });
    await report.check("Capture response", {
      actual: Object.fromEntries(
        Object.keys(expectedCapture).map((field) => [field, response[field]]),
      ),
      expected: expectedCapture,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  // Connectors with asynchronous capture (e.g. Checkout.com) return
  // "processing" immediately. Poll until the capture settles so the
  // refund is accepted by HS.
  if (captureResponse.status !== "succeeded") {
    await report.step("Wait for the capture to settle", async () => {
      await expect.poll(
        async () => {
          const r = await payments.retrievePayment(payment.payment_id, { force_sync: true });
          return r.status;
        },
        { message: "Capture did not settle within the timeout", timeout: 30_000, intervals: [2_000] },
      ).toBe("succeeded");
    });
  }

  const refund = await report.step("Submit a full refund", async () => {
    const response = await refunds.createRefund("full-refund", request("refunds/create.json", {
      payment_id: payment.payment_id,
      amount: 6000,
    }));
    const expectedRefund = expected("refund-submission-fields", {
      status: "succeeded",
      amount: 6000,
      currency: "USD",
      payment_id: payment.payment_id,
    });
    await report.check("Refund submission", {
      actual: Object.fromEntries(
        Object.keys(expectedRefund).map((field) => [field, response[field]]),
      ),
      expected: expectedRefund,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  await report.check("Recorded refund outcome", {
    actual: await databaseEvidence.readRefund(refund.refund_id, payment.payment_id),
    expected: expected("refund-recorded-outcome", {
      status: "success",
      connectorRefundIdPresent: true,
      paymentIdMatches: true,
    }),
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
