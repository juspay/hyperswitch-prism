import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createContact,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_PAYMENT_AMOUNT, WALLET_PARTIAL_REFUND_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — partial refund after capture",
  description:
    "Create and confirm a Google Pay payment with automatic capture, then submit a partial refund. Verify the refund is accepted with the correct partial amount and recorded.",
  verifies:
    "Verify the Google Pay payment succeeds, the partial refund is accepted with correct amount and payment reference, and the recorded refund outcome matches.",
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
  merchant, payments, refunds, googlePayPayload, report, databaseEvidence, expected,
}) => {
  const amount = WALLET_PAYMENT_AMOUNT;
  const refundAmount = WALLET_PARTIAL_REFUND_AMOUNT;
  const contact = createContact();

  const payment = await report.step("Create and capture a Google Pay payment", async () => {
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
    await report.check("Payment captured", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountReceived: response.amount_received,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        errorCode: response.error_code,
      },
      expected: {
        status: "succeeded",
        amount,
        amountReceived: amount,
        paymentMethod: "wallet",
        paymentMethodType: "google_pay",
        errorCode: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  const refund = await report.step("Submit a partial refund", async () => {
    const response = await refunds.createRefund(
      "partial-refund",
      request("refunds/create.json", {
        payment_id: payment.payment_id,
        amount: refundAmount,
        reason: "CUSTOMER REQUEST",
      }),
    );
    const expectedRefund = expected("refund-submission-fields", {
      status: "succeeded",
      amount: refundAmount,
      currency: "USD",
      payment_id: payment.payment_id,
      error_code: null,
      error_message: null,
    });
    await report.check("Refund submission response", {
      actual: Object.fromEntries(
        Object.keys(expectedRefund).map((field) => [field, response[field]]),
      ),
      expected: expectedRefund,
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    await report.check("Refund reference generated", {
      actual: response.refund_id.trim().length > 0,
      expected: true,
    }, ({ actual, expected }) => expect(actual).toBe(expected));
    return response;
  });

  const recordedOutcome = expected("refund-recorded-outcome", {
    status: "success",
    connectorRefundIdPresent: true,
    paymentIdMatches: true,
  });
  if (refund.status === "pending" && recordedOutcome.status === "success") {
    await report.step("Verify the refund completes", async () => {
      await expect.poll(
        async () => {
          const response = await refunds.retrieveRefund(refund.refund_id, { force_sync: true });
          return {
            status: response.status,
            sameRefund: response.refund_id === refund.refund_id,
            samePayment: response.payment_id === payment.payment_id,
            amount: response.amount,
          };
        },
        { timeout: 30_000, intervals: [2_000] },
      ).toEqual({ status: "succeeded", sameRefund: true, samePayment: true, amount: refundAmount });
    });
  }

  await report.step("Verify recorded refund", async () => {
    const recorded = await databaseEvidence.readRefund(
      refund.refund_id,
      payment.payment_id,
    );
    await report.check("Recorded refund outcome", {
      actual: recorded,
      expected: recordedOutcome,
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });
});
