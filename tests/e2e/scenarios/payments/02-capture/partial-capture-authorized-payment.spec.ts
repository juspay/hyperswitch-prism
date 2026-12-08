import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { scenarioFromFile } from "../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createOrderItem,
  createReference,
} from "../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Capture an authorized card payment",
  description:
    "Authorize with inline or separate confirmation. Capture part of a No3DS authorization or all or part of an authorization after a browser 3DS challenge.",
  verifies:
    "Verify authorization, browser authentication where required, the captured amount, payment identity, processor reference, and recorded UCS outcome.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [{ payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] }],
    },
  },
});

test.use({ scenario });
for (const separate of [false, true]) {
  const captureAmount = separate ? 2000 : 2500;
  test.describe(() => {
    test(separate ? "Partially capture a No3DS payment after separate confirmation" : "Partially capture an authorized No3DS card payment", async ({ connector, merchant, payments, databaseEvidence, report, expected }) => {
      const billingAddress = createAddress();
      const shippingAddress = createAddress({ line1: "2" });
      const customer = createCustomer();
      const phone = { number: customer.phone, country_code: customer.phone_country_code };
      const orderDetails = [createOrderItem({ quantity: 2, amount: 3000 })];
      const payment = await report.step("Authorize the payment", async () => {
        const created = await payments.createPayment("partial-capture-authorization", request("payments/card-payment.json", {
          profile_id: merchant.profileId,
          confirm: !separate,
          authentication_type: "no_three_ds",
          capture_method: "manual",
          payment_method_data: { card: createCard(connector.card) },
          billing: { address: billingAddress, phone, email: customer.email },
          shipping: { address: shippingAddress, phone, email: customer.email },
          browser_info: createBrowserInfo(),
          customer,
          description: "Synthetic partial-capture authorization",
          metadata: { operation: "partial_capture" },
          merchant_order_reference_id: createReference("order"),
          order_details: orderDetails,
        }));
        if (separate) {
          expect(created).toMatchObject({ status: "requires_confirmation", amount: 6000, currency: "USD" });
        }
        const response = separate
          ? await payments.confirmPayment("partial-capture-confirmation", created.payment_id, {
              profile_id: merchant.profileId,
            })
          : created;
        await report.check(
          "Partial-capture authorization fields",
          {
            actual: select(response, ["status", "amount", "currency", "amount_capturable", "amount_received", "capture_method", "connector", "merchant_id", "profile_id", "merchant_connector_id", "error_code", "error_message"]),
            expected: expected("partial-capture-authorization-fields", {
              status: "requires_capture", amount: 6000, currency: "USD", amount_capturable: 6000,
              amount_received: null, capture_method: "manual", connector: connector.id,
              merchant_id: merchant.merchantId, profile_id: merchant.profileId,
              merchant_connector_id: merchant.merchantConnectorId, error_code: null, error_message: null,
            }),
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        return response;
      });

      const captureFields = expected("partial-capture-fields", {
        status: "partially_captured", payment_id: payment.payment_id, amount: 6000,
        currency: "USD", amount_capturable: 0, amount_received: captureAmount,
        capture_method: "manual", connector: connector.id, error_code: null, error_message: null,
      });
      await report.step("Capture part of the authorization", async () => {
        const response = await payments.capturePayment("partial-capture", payment.payment_id, request("payments/capture.json", {
          amount_to_capture: captureAmount,
          statement_descriptor_suffix: "PARTIAL",
        }));
        await report.check(
          "Partial-capture response fields",
          {
            actual: select(response, ["status", "payment_id", "amount", "currency", "amount_capturable", "amount_received", "capture_method", "connector", "error_code", "error_message"]),
            expected: captureFields,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
      });

      await report.step("Retrieve the capture state", async () => {
        const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        expect(response).toMatchObject({
          payment_id: payment.payment_id,
          status: captureFields.status,
          amount_received: captureFields.amount_received,
          amount_capturable: captureFields.amount_capturable,
        });
      });

      const recorded = await databaseEvidence.readPayment(payment.payment_id);
      await report.check(
        "Recorded partial-capture outcome",
        {
          actual: recorded,
          expected: expected("partial-capture-recorded-outcome", {
            gateway: "unified_connector_service", attemptStatus: "partial_charged",
            connectorTransactionIdPresent: true, customerRecordExists: true,
          }),
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  });
}

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map((field) => [field, response[field]]));
}
