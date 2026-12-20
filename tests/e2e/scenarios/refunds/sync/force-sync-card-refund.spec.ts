import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Force-sync a card refund through UCS",
  description: "Capture a card payment, submit a partial refund, and request a processor read of the completed refund.",
  verifies: "Verify the retrieved refund and check for a correlated UCS refund-sync connector call when evidence is available.",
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
  connector, customer, merchant, payments, refunds, databaseEvidence, report,
}) => {
  const payment = await report.step("Capture a card payment", async () => {
    const response = await payments.createPayment("refund-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    expect(response).toMatchObject({
      status: "succeeded", amount_received: 6000, customer_id: customer.id,
    });
    return response;
  });
  const refund = await report.step("Submit a partial refund", () =>
    refunds.createRefund("refund-to-sync", request("refunds/create.json", { payment_id: payment.payment_id, amount: 2000 })),
  );

  // Connectors with asynchronous refunds (e.g. Checkout.com) return
  // "pending" immediately. Poll until the refund reaches terminal status
  // before exercising the force-sync GET.
  if (refund.status !== "succeeded") {
    await report.step("Wait for the refund to reach terminal status", async () => {
      await expect.poll(
        async () => {
          const r = await refunds.retrieveRefund(refund.refund_id, { force_sync: true });
          return r.status;
        },
        { message: "Refund did not reach terminal status within the timeout", timeout: 30_000, intervals: [2_000] },
      ).toBe("succeeded");
    });
  }

  await report.step("Force-sync the refund", async () => {
    // HS normally serves terminal refunds from storage. This flag requests
    // a connector read even when the connector has already returned success.
    const response = await refunds.retrieveRefund(refund.refund_id, {
      force_sync: true,
      all_keys_required: true,
    });
    await report.check("Refund sync outcome", {
      actual: {
        refund_id: response.refund_id, payment_id: response.payment_id,
        amount: response.amount, status: response.status,
      },
      expected: {
        refund_id: refund.refund_id, payment_id: payment.payment_id,
        amount: 2000, status: "succeeded",
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });
  await report.checkUcs(
    "UCS read the refund from the connector",
    { method: "GET", path: `/refunds/${refund.refund_id}`, flow: "Rsync" },
    { found: true },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );
  await report.check("Recorded refund outcome", {
    actual: await databaseEvidence.readRefund(refund.refund_id, payment.payment_id),
    expected: {
      status: "success", connectorRefundIdPresent: true, paymentIdMatches: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
