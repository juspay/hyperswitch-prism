import { expect } from "@playwright/test";
import { ucsAuditAvailable } from "../../../framework/evidence/ucs-audit.js";
import { test } from "../../../framework/fixtures.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Card refund synchronization",
  description: "Capture a card payment, submit a partial refund, and force a processor read of the completed refund.",
  verifies: "Verify the refund amount, status, recorded processor reference, and a correlated UCS refund-sync connector call.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [{
        payment_method: "card",
        payment_method_types: [{ payment_method_type: "credit" }],
      }],
    },
  },
});

test.use({ scenario });
test.skip(
  ({ connector }) => !connector.sandboxCardChecks?.refundSync,
  "The sandbox has no validated force-sync flow for card refunds",
);

test("Force-sync a card refund through UCS", async ({
  connector, customer, merchant, payments, refunds, databaseEvidence, report,
}, info) => {
  const payment = await report.step("Capture a card payment", async () => {
    const response = await payments.createPayment("refund-payment", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: 6000,
      currency: "USD",
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    });
    expect(response).toMatchObject({
      status: "succeeded", amount_received: 6000, customer_id: customer.id,
    });
    return response;
  });
  const refund = await report.step("Submit a partial refund", () =>
    refunds.createRefund("refund-to-sync", { payment_id: payment.payment_id, amount: 2000 }),
  );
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
  if (ucsAuditAvailable()) {
    expect(info.attachments.map(({ name }) => name)).toContain(
      `GET /refunds/${refund.refund_id} / Rsync / ConnectorCall`,
    );
  }
  await report.check("Recorded refund outcome", {
    actual: await databaseEvidence.readRefund(refund.refund_id, payment.payment_id),
    expected: {
      status: "success", connectorRefundIdPresent: true, paymentIdMatches: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
