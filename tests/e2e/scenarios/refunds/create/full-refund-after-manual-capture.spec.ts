import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Fully refund a manually captured card payment",
  description: "Authorize a No3DS card payment, capture the full amount, verify the full capture completes, and submit a full refund.",
  verifies: "Verify the authorization, full capture, refund amount and status, and the recorded UCS payment and refund relationship.",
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
  const baseAmount = connector.baseAmount ?? 6000;
  const baseCurrency = connector.currency ?? "USD";

  const payment = await report.step("Authorize a manual-capture card payment", async () => {
    const response = await payments.createPayment("manual-capture-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: baseAmount,
      currency: baseCurrency,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "manual",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    await report.check("Authorized payment", {
      actual: {
        status: response.status,
        amount: response.amount,
        capturable: response.amount_capturable,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
      },
      expected: {
        status: "requires_capture", amount: baseAmount, capturable: baseAmount,
        connector: connector.id, customerMatches: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  const captureResponse = await report.step("Capture the full authorized amount", async () => {
    const response = await payments.capturePayment("full-capture", payment.payment_id,
      request("payments/capture.json", { amount_to_capture: baseAmount }),
    );
    const expectedCapture = expected("capture-fields", {
      status: "succeeded",
      amount: baseAmount,
      amount_received: baseAmount,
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

  if (captureResponse.status !== "succeeded") {
    await report.step("Wait for the capture to settle", async () => {
      await expect.poll(
        async () => {
          const response = await payments.retrievePayment(payment.payment_id, { force_sync: true });
          return {
            status: response.status,
            received: response.amount_received,
            capturable: response.amount_capturable,
          };
        },
        { message: "Full capture did not complete within the timeout", timeout: 30_000, intervals: [2_000] },
      ).toEqual({ status: "succeeded", received: baseAmount, capturable: 0 });
    });
  }

  const refund = await report.step("Submit a full refund", async () => {
    const response = await refunds.createRefund("full-refund", request("refunds/create.json", {
      payment_id: payment.payment_id,
      amount: baseAmount,
    }));
    const expectedRefund = expected("refund-submission-fields", {
      status: "succeeded",
      amount: baseAmount,
      currency: baseCurrency,
      paymentMatches: true,
    });
    await report.check("Refund submission", {
      actual: {
        status: response.status,
        amount: response.amount,
        currency: response.currency,
        paymentMatches: response.payment_id === payment.payment_id,
      },
      expected: expectedRefund,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));

  await report.check("Recorded refund outcome", {
    actual: await databaseEvidence.readRefund(refund.refund_id, payment.payment_id),
    expected: expected("refund-recorded-outcome", {
      status: "success",
      connectorRefundIdPresent: true,
      paymentIdMatches: true,
    }),
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
