import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { createAddress, createCard } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Force-sync an authorized No3DS card payment",
  description: "Authorize a No3DS card payment for manual capture, then retrieve it with force_sync while the authorization is still open.",
  verifies: "Verify that the same payment remains authorized for the full amount, and check for the correlated UCS payment-sync call when evidence is available.",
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
  connector, customer, merchant, payments, databaseEvidence, report,
}) => {
  const payment = await report.step("Authorize a No3DS card payment", async () => {
    const response = await payments.createPayment("payment-for-sync", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "manual",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    await report.check("Authorized payment", {
      actual: {
        status: response.status,
        amountCapturable: response.amount_capturable,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
      },
      expected: {
        status: "requires_capture", amountCapturable: 6000,
        connector: connector.id, customerMatches: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.step("Force-sync the authorized payment", async () => {
    const response = await payments.retrievePayment(payment.payment_id, { force_sync: true });
    await report.check("Synchronized payment response", {
      actual: {
        status: response.status,
        amount: response.amount,
        currency: response.currency,
        received: response.amount_received,
        capturable: response.amount_capturable,
        method: response.payment_method,
        connector: response.connector,
        paymentMatches: response.payment_id === payment.payment_id,
        customerMatches: response.customer_id === customer.id,
        merchantMatches: response.merchant_id === merchant.merchantId,
        profileMatches: response.profile_id === merchant.profileId,
        connectorAccountMatches: response.merchant_connector_id === merchant.merchantConnectorId,
        errorCode: response.error_code,
        errorMessage: response.error_message,
      },
      expected: {
        status: "requires_capture",
        amount: 6000,
        currency: "USD",
        received: null,
        capturable: 6000,
        method: "card",
        connector: connector.id,
        paymentMatches: true,
        customerMatches: true,
        merchantMatches: true,
        profileMatches: true,
        connectorAccountMatches: true,
        errorCode: null,
        errorMessage: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });

  await report.checkUcs(
    "UCS read the payment from the connector",
    { method: "GET", path: `/payments/${payment.payment_id}`, flow: "Psync" },
    { found: true },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );

  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "authorized",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
