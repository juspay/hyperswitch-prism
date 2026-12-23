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
  connector, customer, merchant, payments, refunds, databaseEvidence, report, expected,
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
  const refund = await report.step("Submit a partial refund", async () => {
    const response = await refunds.createRefund("refund-to-sync", request("refunds/create.json", {
      payment_id: payment.payment_id,
      amount: 2000,
    }));
    expect(response).toMatchObject({
      payment_id: payment.payment_id,
      amount: 2000,
      ...expected("refund-submission-fields", { status: "succeeded" }),
    });
    return response;
  });

  await report.step("Force-sync the refund to terminal success", async () => {
    const readRefund = async () => {
      const response = await refunds.retrieveRefund(refund.refund_id, {
        force_sync: true,
        all_keys_required: true,
      });
      return {
        sameRefund: response.refund_id === refund.refund_id,
        samePayment: response.payment_id === payment.payment_id,
        amount: response.amount,
        status: response.status,
      };
    };
    const terminal = { sameRefund: true, samePayment: true, amount: 2000, status: "succeeded" };
    if (refund.status === "pending") {
      await expect.poll(readRefund, { timeout: 30_000, intervals: [2_000] }).toEqual(terminal);
    } else {
      await report.check("Refund sync outcome", {
        actual: await readRefund(),
        expected: terminal,
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    }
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
