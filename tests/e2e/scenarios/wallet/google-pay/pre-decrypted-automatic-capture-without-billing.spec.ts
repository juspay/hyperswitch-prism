import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createBrowserInfo,
  createContact,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_PAYMENT_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — automatic capture without billing",
  description:
    "Create and confirm a guest Google Pay payment without billing, shipping or customer details. Verify the processor captures the full amount with minimal context.",
  verifies:
    "Verify Google Pay succeeds without billing/shipping/customer, payment captures the full amount, and billing-absent fields remain null.",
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

  const payment = await report.step("Create and confirm Google Pay without billing", async () => {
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
        browser_info: createBrowserInfo(),
        payment_method_data: googlePayData(googlePayPayload),
      },
    ));
    await report.check("Payment outcome", {
      actual: {
        status: response.status,
        amount: response.amount,
        amountReceived: response.amount_received,
        currency: response.currency,
        paymentMethod: response.payment_method,
        paymentMethodType: response.payment_method_type,
        connector: response.connector,
        errorCode: response.error_code,
      },
      expected: {
        status: "succeeded",
        amount,
        amountReceived: amount,
        currency: "USD",
        paymentMethod: "wallet",
        paymentMethodType: "google_pay",
        connector: connector.id,
        errorCode: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));

    await report.check("Billing and shipping absent", {
      actual: {
        billing: response.billing,
        shipping: response.shipping,
      },
      expected: {
        billing: null,
        shipping: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));

    return response;
  });

  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
    },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
});
