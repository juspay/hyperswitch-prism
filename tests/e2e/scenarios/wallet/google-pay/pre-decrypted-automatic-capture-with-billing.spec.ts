import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createCustomer,
  createOrderItem,
  createReference,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_PAYMENT_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — automatic capture with full billing",
  description:
    "Create and confirm a Google Pay payment with complete billing, shipping, customer and order details. Verify the processor captures the full amount and all submitted details are preserved.",
  verifies:
    "Verify Google Pay succeeds with full billing/shipping/customer context, all details round-trip in the response, and the recorded payment is charged through UCS.",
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
  const billingAddress = createAddress();
  const shippingAddress = createAddress({ line1: "2" });
  const customer = createCustomer();
  const phone = { number: customer.phone, country_code: customer.phone_country_code };
  const orderDetails = [createOrderItem({ quantity: 1, amount: WALLET_PAYMENT_AMOUNT })];
  const orderReference = createReference("order");
  const metadata = { order_type: "one_time", payment_journey: "google_pay" };

  const payment = await report.step("Create and confirm Google Pay with billing", async () => {
    const response = await payments.createPayment("google-pay-payment", request(
      "payments/google-pay-payment.json",
      {
        amount,
        currency: "USD",
        profile_id: merchant.profileId,
        confirm: true,
        capture_method: "automatic",
        authentication_type: "no_three_ds",
        customer,
        email: customer.email,
        billing: { address: billingAddress, phone, email: customer.email },
        shipping: { address: shippingAddress, phone, email: customer.email },
        browser_info: createBrowserInfo(),
        description: "Google Pay order with billing",
        metadata,
        merchant_order_reference_id: orderReference,
        order_details: orderDetails,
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

    await report.check("Billing, shipping and customer preserved", {
      actual: {
        billing: response.billing,
        shipping: response.shipping,
        customer: response.customer,
      },
      expected: {
        billing: { address: billingAddress, phone, email: customer.email },
        shipping: { address: shippingAddress, phone, email: customer.email },
        customer,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));

    return response;
  });

  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(payment.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
