import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createContact,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_PAYMENT_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — automatic capture",
  description:
    "Create and confirm a guest Google Pay payment with a sandbox device-token payload supplied by the merchant. Verify that the processor captures the full amount.",
  verifies:
    "Verify the Google Pay payment type, merchant and connector ownership, full capture and correlated UCS authorization when evidence is available. This scenario starts with decrypted wallet data.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        {
          payment_method: "wallet",
          payment_method_types: [{ payment_method_type: "google_pay" }],
        },
      ],
    },
  },
});

test.use({ scenario });
test(scenario.title, async ({
  connector, merchant, payments, googlePayPayload, report, databaseEvidence,
}) => {
  const amount = WALLET_PAYMENT_AMOUNT;
  const contact = createContact();

  const payment = await report.step("Create and confirm the Google Pay payment", async () => {
    const response = await payments.createPayment("google-pay-payment", request(
      "payments/google-pay-payment.json",
      {
        amount,
        currency: "USD",
        profile_id: merchant.profileId,
        confirm: true,
        capture_method: "automatic",
        authentication_type: "no_three_ds",
        email: contact.email,
        billing: { address: createAddress(), email: contact.email },
        browser_info: createBrowserInfo(),
        payment_method_data: googlePayData(googlePayPayload),
      },
    ));
    await report.check("Captured Google Pay outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountCaptured: response.amount_received,
        amountCapturable: response.amount_capturable,
        currency: response.currency,
        captureMethod: response.capture_method,
        authenticationType: response.authentication_type,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        connector: response.connector,
        merchantMatches: response.merchant_id === merchant.merchantId,
        profileMatches: response.profile_id === merchant.profileId,
        connectorAccountMatches: response.merchant_connector_id === merchant.merchantConnectorId,
        connectorTransactionPresent:
          typeof response.connector_transaction_id === "string" &&
          response.connector_transaction_id.trim().length > 0,
        nextActionAbsent: response.next_action === null,
        errorCode: response.error_code,
        errorMessageAbsent: response.error_message === null,
      },
      expected: {
        status: "succeeded",
        amount,
        amountCaptured: amount,
        amountCapturable: 0,
        currency: "USD",
        captureMethod: "automatic",
        authenticationType: "no_three_ds",
        paymentMethod: "wallet",
        paymentMethodType: "google_pay",
        connector: connector.id,
        merchantMatches: true,
        profileMatches: true,
        connectorAccountMatches: true,
        connectorTransactionPresent: true,
        nextActionAbsent: true,
        errorCode: null,
        errorMessageAbsent: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.checkUcs(
    "UCS authorized the Google Pay payment",
    { method: "POST", path: "/payments", flow: "Authorize" },
    { found: true },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );
  await report.check("Recorded wallet payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
    },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
});
