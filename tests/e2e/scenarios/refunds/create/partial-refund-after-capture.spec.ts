import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { scenarioFromFile } from "../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createReference,
  testReturnUrl,
} from "../../../test-data/index.js";
import { request } from "../../../framework/request.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Partially refund a captured No3DS card payment",
  description:
    "Capture a 6000-unit payment, refund 2500 units, and preserve the remaining captured amount.",
  verifies:
    "Verify the captured payment, exact partial-refund amount and identity, processor refund reference, and recorded refund relationship. Verify that a second refund can consume exactly the remaining captured balance.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        {
          payment_method: "card",
          payment_method_types: [{ payment_method_type: "credit" }],
        },
      ],
    },
  },
});

test.use({ scenario });
test(
  scenario.title,
  async ({ connector, merchant, payments, refunds, databaseEvidence, report, expected }) => {
    const customer = createCustomer();
    const payment = await report.step("Capture the payment", async () => {
      const response = await payments.createPayment("partial-refund-payment", request("payments/card-payment.json", {
        profile_id: merchant.profileId,
        amount: 6000,
        currency: "USD",
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard(connector.card) },
        billing: { address: createAddress(), email: customer.email },
        browser_info: createBrowserInfo(),
        customer,
        description: "Synthetic order for partial refund",
        metadata: { operation: "partial_refund" },
        merchant_order_reference_id: createReference("order"),
        return_url: testReturnUrl,
      }));
      await report.check(
        "Partial-refund payment fields",
        {
          actual: select(response, [
            "status",
            "amount",
            "currency",
            "amount_capturable",
            "amount_received",
            "capture_method",
            "connector",
            "error_code",
            "error_message",
          ]),
          expected: expected("partial-refund-payment-fields", {
            status: "succeeded",
            amount: 6000,
            currency: "USD",
            amount_capturable: 0,
            amount_received: 6000,
            capture_method: "automatic",
            connector: connector.id,
            error_code: null,
            error_message: null,
          }),
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      return response;
    });

    const refund = await report.step("Refund part of the payment", async () => {
      const response = await refunds.createRefund("partial-refund", request("refunds/create.json", {
        payment_id: payment.payment_id,
        amount: 2500,
        reason: "PARTIAL CUSTOMER REFUND",
      }));
      await report.check(
        "Partial-refund submission fields",
        {
          actual: select(response, [
            "status",
            "amount",
            "currency",
            "payment_id",
            "error_code",
            "error_message",
          ]),
          expected: expected("partial-refund-submission-fields", {
            status: "succeeded",
            amount: 2500,
            currency: "USD",
            payment_id: payment.payment_id,
            error_code: null,
            error_message: null,
          }),
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      return response;
    });

    // Connectors with asynchronous refunds (e.g. Checkout.com) return
    // "pending" immediately. Poll until the refund reaches terminal status.
    if (refund.status !== "succeeded") {
      await report.step("Wait for the partial refund to reach terminal status", async () => {
        await expect.poll(
          async () => {
            const r = await refunds.retrieveRefund(refund.refund_id, { force_sync: true });
            return r.status;
          },
          { message: "Partial refund did not reach terminal status within the timeout", timeout: 30_000, intervals: [2_000] },
        ).toBe("succeeded");
      });
    }

    const remainingRefund = await report.step("Refund the remaining captured balance", async () => {
      const balance = 6000 - 2500;
      const response = await refunds.createRefund("remaining-refund", request("refunds/create.json", {
        payment_id: payment.payment_id,
        amount: balance,
      }));
      expect(response).toMatchObject({
        payment_id: payment.payment_id,
        amount: balance,
        currency: "USD",
        ...expected("remaining-refund-status", { status: "succeeded" }),
      });
      expect(response.refund_id === refund.refund_id, "A second refund was created").toBe(false);
      return response;
    });

    if (remainingRefund.status !== "succeeded") {
      await report.step("Wait for the remaining refund to reach terminal status", async () => {
        await expect.poll(
          async () => {
            const r = await refunds.retrieveRefund(remainingRefund.refund_id, { force_sync: true });
            return r.status;
          },
          { message: "Remaining refund did not reach terminal status within the timeout", timeout: 30_000, intervals: [2_000] },
        ).toBe("succeeded");
      });
    }

    const recorded = await databaseEvidence.readRefund(
      refund.refund_id,
      payment.payment_id,
    );
    await report.check(
      "Recorded partial-refund outcome",
      {
        actual: recorded,
        expected: expected("partial-refund-recorded-outcome", {
          status: "success",
          connectorRefundIdPresent: true,
          paymentIdMatches: true,
        }),
      },
      ({ actual, expected }) => expect(actual).toEqual(expected),
    );
  },
);

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map((field) => [field, response[field]]));
}
