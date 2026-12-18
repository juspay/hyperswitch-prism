import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Force-sync a captured No3DS card payment",
  description: "Capture a No3DS card payment and retrieve it with force_sync to request a processor read through UCS.",
  verifies: "Verify the captured payment, the synchronized response, and the correlated UCS PSync connector call when evidence is available.",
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
  connector, customer, merchant, payments, databaseEvidence, report, expected,
}) => {
  const payment = await report.step("Capture a No3DS card payment", async () => {
    const response = await payments.createPayment("payment-for-sync", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    expect(response).toMatchObject({
      status: "succeeded", amount: 6000, amount_received: 6000,
      connector: connector.id, customer_id: customer.id,
    });
    return response;
  });

  await report.step("Force-sync the captured payment", async () => {
    const response = await payments.retrievePayment(payment.payment_id, { force_sync: true });
    const expectedSync = expected("payment-sync-fields", {
      status: "succeeded",
      amount: 6000,
      currency: "USD",
      amount_received: 6000,
      amount_capturable: 0,
      connector: connector.id,
      merchant_id: merchant.merchantId,
      profile_id: merchant.profileId,
      merchant_connector_id: merchant.merchantConnectorId,
      customer_id: customer.id,
      error_code: null,
      error_message: null,
    });
    await report.check("Synchronized payment response", {
      actual: Object.fromEntries(
        Object.keys(expectedSync).map((field) => [field, response[field]]),
      ),
      expected: expectedSync,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    await report.check("Same payment returned", {
      actual: response.payment_id === payment.payment_id,
      expected: true,
    }, ({ actual, expected }) => expect(actual).toBe(expected));
  });

  await report.checkUcs(
    "UCS read the payment from the connector",
    { method: "GET", path: `/payments/${payment.payment_id}`, flow: "Psync" },
    { found: true },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );

  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: expected("payment-sync-recorded-outcome", {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    }),
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
