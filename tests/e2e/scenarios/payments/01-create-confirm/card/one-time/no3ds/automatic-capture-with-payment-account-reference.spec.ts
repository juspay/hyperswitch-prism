import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { request } from "../../../../../../framework/request.js";
import { createAddress, createCard } from "../../../../../../test-data/index.js";
import { scenarioFromFile } from "../../../../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Preserve a card Payment Account Reference",
  description: "Capture a card payment and retrieve it using the same payment ID.",
  verifies: "Verify the response supplies a Payment Account Reference and retrieval preserves it for the configured card.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

for (const brand of ["Visa", "Amex"] as const) {
  test(`Preserve the ${brand} Payment Account Reference`, async ({
    connector, customer, merchant, payments, databaseEvidence, report,
  }) => {
    const card = connector.sandboxCardFixtures?.paymentAccountReferenceCards?.[brand];
    if (!card) throw new Error(`Configure a sandbox ${brand} card with a Payment Account Reference`);
    const payment = await report.step("Confirm the card payment and check PAR", async () => {
      const response = await payments.createPayment("par-payment", request("payments/card-payment.json", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method_data: { card: createCard({ ...connector.card, ...card }) },
        billing: { address: createAddress(), email: customer.email },
        setup_future_usage: "on_session",
      }));
      await report.check("Captured payment and PAR presence", {
        actual: {
          status: response.status,
          customer_id: response.customer_id,
          hasPAR: typeof response.payment_account_reference === "string" &&
            response.payment_account_reference.trim().length > 0,
        },
        expected: { status: "succeeded", customer_id: customer.id, hasPAR: true },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
      return response;
    });
    await report.step("Retrieve the payment and check PAR continuity", async () => {
      const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
      await report.check("Retrieved PAR matches the confirmation", {
        actual: {
          samePAR: response.payment_account_reference === payment.payment_account_reference,
          customer_id: response.customer_id,
        },
        expected: { samePAR: true, customer_id: customer.id },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    });
    await report.check("Recorded payment outcome", {
      actual: await databaseEvidence.readPayment(payment.payment_id),
      expected: {
        gateway: "unified_connector_service", attemptStatus: "charged",
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
}
