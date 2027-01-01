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
  title: "Pre-decrypted Google Pay — create then confirm",
  description:
    "Create a Google Pay payment without confirming it, verify the requires_confirmation state, then confirm and verify the successful charge.",
  verifies:
    "Verify the payment starts in requires_confirmation, confirmation succeeds with the expected captured amount, and the recorded UCS attempt reflects a charged outcome.",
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
  connector, merchant, payments, googlePayPayload, report, databaseEvidence, expected,
}) => {
  const amount = WALLET_PAYMENT_AMOUNT;
  const contact = createContact();

  const created = await report.step("Create the Google Pay payment without confirmation", async () => {
    const response = await payments.createPayment("google-pay-payment", request(
      "payments/google-pay-payment.json",
      {
        amount,
        currency: "USD",
        profile_id: merchant.profileId,
        confirm: false,
        capture_method: "automatic",
        authentication_type: "no_three_ds",
        email: contact.email,
        billing: { address: createAddress(), email: contact.email },
        browser_info: createBrowserInfo(),
        payment_method_data: googlePayData(googlePayPayload),
      },
    ));
    await report.check("Created payment state", {
      actual: {
        status: response.status,
        amount: response.amount,
        currency: response.currency,
        paymentMethod: response.payment_method,
      },
      expected: {
        status: "requires_confirmation",
        amount,
        currency: "USD",
        paymentMethod: "wallet",
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  const payment = await report.step("Confirm the Google Pay payment", async () => {
    const response = await payments.confirmPayment(
      "confirm-payment",
      created.payment_id,
      {
        profile_id: merchant.profileId,
        payment_method: "wallet",
        payment_method_type: "google_pay",
        browser_info: createBrowserInfo(),
        payment_method_data: googlePayData(googlePayPayload),
      },
    );
    await report.check("Confirmed payment outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountReceived: response.amount_received,
        currency: response.currency,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        connector: response.connector,
        merchantMatches: response.merchant_id === merchant.merchantId,
        profileMatches: response.profile_id === merchant.profileId,
        connectorAccountMatches: response.merchant_connector_id === merchant.merchantConnectorId,
        errorCode: response.error_code,
      },
      expected: expected("confirmation-fields", {
        status: "succeeded",
        amount,
        amountReceived: amount,
        currency: "USD",
        paymentMethod: "wallet",
        paymentMethodType: "google_pay",
        connector: connector.id,
        merchantMatches: true,
        profileMatches: true,
        connectorAccountMatches: true,
        errorCode: null,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.step("Verify recorded payment outcome", async () => {
    const recorded = await databaseEvidence.readPayment(payment.payment_id);
    await report.check("Recorded payment outcome", {
      actual: recorded,
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "charged",
        connectorTransactionIdPresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});
