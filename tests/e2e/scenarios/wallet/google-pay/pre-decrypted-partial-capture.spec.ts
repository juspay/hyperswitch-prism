import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createContact,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_CAPTURE_AMOUNT, WALLET_PAYMENT_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — partial capture",
  description:
    "Authorize a Google Pay payment with manual capture, then capture only part of the authorization. Verify the partial capture amount and status.",
  verifies:
    "Verify the authorization holds the correct amount, partial capture succeeds with the expected partial amount received, and the recorded UCS attempt reflects a partial_charged outcome.",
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
  const captureAmount = WALLET_CAPTURE_AMOUNT;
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

  await report.step("Partially capture the authorization", async () => {
    const response = await payments.capturePayment(
      "partial-capture",
      payment.payment_id,
      request("payments/capture.json", { amount_to_capture: captureAmount }),
    );
    await report.check("Partial capture outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountCapturable: response.amount_capturable,
        amountReceived: response.amount_received,
        paymentId: response.payment_id === payment.payment_id,
        errorCode: response.error_code,
      },
      expected: expected("partial-capture-fields", {
        status: "partially_captured",
        amount,
        amountCapturable: 0,
        amountReceived: captureAmount,
        paymentId: true,
        errorCode: null,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });

  await report.step("Verify recorded partial capture outcome", async () => {
    const recorded = await databaseEvidence.readPayment(payment.payment_id);
    await report.check("Recorded partial capture outcome", {
      actual: recorded,
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "partial_charged",
        connectorTransactionIdPresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});
