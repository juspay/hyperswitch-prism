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
  title: "Pre-decrypted Google Pay — manual capture then full capture",
  description:
    "Authorize a Google Pay payment with manual capture, verify the held amount, then capture the full authorization.",
  verifies:
    "Verify the authorization holds the correct amount, full capture succeeds with the expected amount received, and the recorded UCS attempt reflects a charged outcome.",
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

  const payment = await report.step("Authorize the Google Pay payment", async () => {
    const response = await payments.createPayment("google-pay-payment", request(
      "payments/google-pay-payment.json",
      {
        amount,
        currency: "USD",
        profile_id: merchant.profileId,
        confirm: true,
        capture_method: "manual",
        authentication_type: "no_three_ds",
        email: contact.email,
        billing: { address: createAddress(), email: contact.email },
        browser_info: createBrowserInfo(),
        payment_method_data: googlePayData(googlePayPayload),
      },
    ));
    await report.check("Authorization outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountCapturable: response.amount_capturable,
        amountReceived: response.amount_received,
        currency: response.currency,
        captureMethod: response.capture_method,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        connector: response.connector,
        merchantMatches: response.merchant_id === merchant.merchantId,
        profileMatches: response.profile_id === merchant.profileId,
        connectorAccountMatches: response.merchant_connector_id === merchant.merchantConnectorId,
        errorCode: response.error_code,
      },
      expected: expected("authorization-fields", {
        status: "requires_capture",
        amount,
        amountCapturable: amount,
        amountReceived: null,
        currency: "USD",
        captureMethod: "manual",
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

  await report.step("Capture the full authorization", async () => {
    const response = await payments.capturePayment(
      "full-capture",
      payment.payment_id,
      request("payments/capture.json", { amount_to_capture: amount }),
    );
    await report.check("Full capture outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountCapturable: response.amount_capturable,
        amountReceived: response.amount_received,
        paymentId: response.payment_id === payment.payment_id,
        errorCode: response.error_code,
      },
      expected: expected("capture-fields", {
        status: "succeeded",
        amount,
        amountCapturable: 0,
        amountReceived: amount,
        paymentId: true,
        errorCode: null,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });

  await report.step("Verify recorded capture outcome", async () => {
    const recorded = await databaseEvidence.readPayment(payment.payment_id);
    await report.check("Recorded capture outcome", {
      actual: recorded,
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "charged",
        connectorTransactionIdPresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});
