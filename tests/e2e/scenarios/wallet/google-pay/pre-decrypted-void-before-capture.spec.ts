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
  title: "Pre-decrypted Google Pay — void before capture",
  description:
    "Authorize a Google Pay payment with manual capture, verify the held amount, then cancel the authorization before capture.",
  verifies:
    "Verify the authorization holds the correct amount, cancellation releases the capturable amount, and the recorded UCS attempt reflects a voided outcome.",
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
  merchant, payments, googlePayPayload, report, databaseEvidence, expected,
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
        captureMethod: response.capture_method,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        errorCode: response.error_code,
      },
      expected: expected("authorization-fields", {
        status: "requires_capture",
        amount,
        amountCapturable: amount,
        amountReceived: null,
        captureMethod: "manual",
        paymentMethod: "wallet",
        paymentMethodType: "google_pay",
        errorCode: null,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.step("Cancel the full authorization", async () => {
    const response = await payments.cancelPayment(
      "full-void",
      payment.payment_id,
      request("payments/cancel.json"),
    );
    await report.check("Cancellation outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountCapturable: response.amount_capturable,
        amountReceived: response.amount_received,
        paymentId: response.payment_id === payment.payment_id,
        errorCode: response.error_code,
      },
      expected: expected("cancellation-fields", {
        status: "cancelled",
        amount,
        amountCapturable: 0,
        amountReceived: null,
        paymentId: true,
        errorCode: null,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });

  await report.step("Verify recorded void outcome", async () => {
    const recorded = await databaseEvidence.readPayment(payment.payment_id);
    await report.check("Recorded void outcome", {
      actual: recorded,
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "voided",
        connectorTransactionIdPresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});
