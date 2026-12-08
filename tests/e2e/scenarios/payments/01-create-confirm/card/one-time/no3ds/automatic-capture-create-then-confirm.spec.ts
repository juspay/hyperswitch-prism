import { expect } from "@playwright/test";
import { ucsAuditAvailable } from "../../../../../../framework/evidence/ucs-audit.js";
import { test } from "../../../../../../framework/fixtures.js";
import { scenarioFromFile } from "../../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createOrderItem,
  createReference,
  testReturnUrl,
} from "../../../../../../test-data/index.js";
import { request } from "../../../../../../framework/request.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "One-time No3DS card — automatic capture, create then confirm",
  description:
    "Create a payment without confirming it, check the eligible checkout methods with client authentication, then confirm it with the server key and automatic capture.",
  verifies:
    "Check requires_confirmation and eligible card credit before confirmation, then verify a successful charge, UCS routing, ownership, amounts, and preserved checkout details. Where configured, verify that the billing descriptor reaches the processor and is returned by retrieval.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        {
          payment_method: "card",
          payment_method_types: [
            {
              payment_method_type: "credit",
              card_networks: ["Visa"],
            },
          ],
        },
      ],
    },
  },
});

test.use({ scenario });
test(
  scenario.title,
  async ({ connector, merchant, payments, paymentMethods, databaseEvidence, report, expected }) => {
    const billingAddress = createAddress();
    const shippingAddress = createAddress({ line1: "2" });
    const customer = createCustomer();
    const phone = {
      number: customer.phone,
      country_code: customer.phone_country_code,
    };
    const metadata = { order_type: "one_time", fulfillment: "delivery" };
    const description = "Test order";
    const orderReference = createReference("order");
    const orderDetails = [createOrderItem({ quantity: 2, amount: 3000 })];
    const browserInfo = createBrowserInfo();
    const created = await report.step(
      "Create payment without confirmation",
      async () => {
        const response = await payments.createPayment("initial-payment", request("payments/card-payment.json", {
          profile_id: merchant.profileId,
          amount: 6000,
          currency: "USD",
          confirm: false,
          authentication_type: "no_three_ds",
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: { card: createCard(connector.card) },
          billing: {
            address: billingAddress,
            phone,
            email: customer.email,
          },
          shipping: { address: shippingAddress, phone, email: customer.email },
          browser_info: browserInfo,
          customer,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
          order_details: orderDetails,
          return_url: testReturnUrl,
        }));

        await report.check(
          "Created payment",
          {
            actual: {
              status: response.status,
              amount: response.amount,
              currency: response.currency,
              paymentMethod: response.payment_method,
            },
            expected: {
              status: "requires_confirmation",
              amount: 6000,
              currency: "USD",
              paymentMethod: "card",
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return response;
      },
    );

    await report.step(
      "Verify checkout offers credit cards for this payment",
      async () => {
        const response = await paymentMethods.listEligibleForPayment(created);
        const methods = response.payment_methods;
        const offersCredit =
          Array.isArray(methods) &&
          methods.some(
            (method: unknown) =>
              isObject(method) &&
              method.payment_method === "card" &&
              Array.isArray(method.payment_method_types) &&
              method.payment_method_types.some(
                (type: unknown) =>
                  isObject(type) &&
                  type.payment_method_type === "credit" &&
                  Array.isArray(type.card_networks) &&
                  type.card_networks.some(
                    (network: unknown) =>
                      isObject(network) &&
                      network.card_network === "Visa" &&
                      Array.isArray(network.eligible_connectors) &&
                      network.eligible_connectors.includes(connector.id),
                  ),
              ),
          );
        await report.check(
          "HS offers Visa credit through the configured connector",
          { actual: offersCredit, expected: true },
          ({ actual, expected }) => expect(actual).toBe(expected),
        );
      },
    );

    const payment = await report.step(
      "Confirm payment using the server key",
      async () => {
        const response = await payments.confirmPayment(
          "confirm-payment",
          created.payment_id,
          {
            profile_id: merchant.profileId,
            browser_info: browserInfo,
            return_url: testReturnUrl,
          },
        );

        const expectedConfirmation = expected("confirmation-fields", {
          status: "succeeded",
          error_code: null,
          error_message: null,
          error_details: null,
          issuer_error_code: null,
          issuer_error_message: null,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          connector: connector.id,
          merchant_connector_id: merchant.merchantConnectorId,
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          authentication_type: "no_three_ds",
          amount: 6000,
          net_amount: 6000,
          amount_capturable: 0,
          currency: "USD",
          amount_received: 6000,
          setup_future_usage: null,
          next_action: null,
          mandate_id: null,
          mandate_data: null,
          connector_mandate_id: null,
          attempt_count: 1,
          email: customer.email,
          customer_id: customer.id,
          name: customer.name,
          phone: customer.phone,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
        });
        // Report only the selected fields, never the complete payment response.
        await report.check(
          "Confirmation fields",
          {
            actual: Object.fromEntries(
              Object.keys(expectedConfirmation).map((field) => [
                field,
                response[field],
              ]),
            ),
            expected: expectedConfirmation,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        await report.check(
          "Customer, addresses, browser and order details",
          {
            actual: {
              billing: response.billing,
              shipping: response.shipping,
              customer: response.customer,
              browser_info: response.browser_info,
              order_details: response.order_details,
            },
            expected: expected("customer-and-order-details", {
              billing: {
                address: billingAddress,
                phone,
                email: customer.email,
              },
              shipping: {
                address: shippingAddress,
                phone,
                email: customer.email,
              },
              customer,
              browser_info: browserInfo,
              order_details: orderDetails,
            }),
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );

        // Compare URL values after standard URL normalization.
        const actualReturnUrl = response.return_url;
        await report.check(
          "Return URL",
          {
            actual:
              typeof actualReturnUrl === "string"
                ? new URL(actualReturnUrl).href
                : null,
            expected: new URL(testReturnUrl).href,
          },
          ({ actual, expected }) => expect(actual).toBe(expected),
        );

        // Report presence and validity rather than exposing generated references.
        await report.check(
          "Generated payment references",
          {
            actual: {
              paymentIdPresent:
                typeof response.payment_id === "string" &&
                response.payment_id.trim().length > 0,
              connectorTransactionIdPresent:
                typeof response.connector_transaction_id === "string" &&
                response.connector_transaction_id.trim().length > 0,
            },
            expected: {
              paymentIdPresent: true,
              connectorTransactionIdPresent: true,
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return response;
      },
    );

    // Read stored facts without triggering connector synchronization.
    await report.step("Verify recorded automatic payment", async () => {
      const recorded = await databaseEvidence.readPayment(payment.payment_id);
      await report.check(
        "Recorded payment outcome",
        {
          actual: recorded,
          expected: {
            gateway: "unified_connector_service",
            attemptStatus: "charged",
            connectorTransactionIdPresent: true,
            customerRecordExists: true,
          },
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  },
);

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.sandboxCardChecks?.billingDescriptor,
    "The sandbox has no validated billing descriptor field mapping",
  );
  test("Capture a card payment with a billing descriptor", async ({
    connector, customer, merchant, payments, databaseEvidence, report,
  }, info) => {
    const auditFields = connector.sandboxCardChecks?.billingDescriptor;
    if (!auditFields) throw new Error("Configure the connector's descriptor field mapping");
    const billingDescriptor = {
      statement_descriptor: "QA-BillingDesc",
      statement_descriptor_suffix: "SUFFIX1",
    };
    const created = await report.step("Create the payment with a billing descriptor", () =>
      payments.createPayment("descriptor-payment", request("payments/card-payment.json", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        amount: 6540,
        confirm: false,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: null,
        payment_method_type: null,
        statement_descriptor_name: null,
        statement_descriptor_suffix: null,
        billing_descriptor: billingDescriptor,
      })),
    );
    expect(created.status).toBe("requires_payment_method");
    await report.step("Confirm the card payment", async () => {
      const response = await payments.confirmPayment("descriptor-confirm", created.payment_id, {
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard(connector.card) },
        billing: { address: createAddress(), email: customer.email },
        setup_future_usage: "on_session",
        return_url: testReturnUrl,
      });
      expect(response).toMatchObject({
        status: "succeeded", amount_received: 6540, customer_id: customer.id,
      });
    });
    if (ucsAuditAvailable()) {
      const authorize = info.attachments.find(({ name }) =>
        name === `POST /payments/${created.payment_id}/confirm / Authorize / ConnectorCall`,
      );
      if (!authorize?.body) throw new Error("Missing Authorize audit event");
      const event: unknown = JSON.parse(authorize.body.toString("utf8"));
      if (!isObject(event)) {
        throw new Error("Authorize audit event has no request data");
      }
      const requestData = event.request_data;
      if (!isObject(requestData)) {
        throw new Error("Authorize audit request has no billing descriptor");
      }
      await report.check("Descriptor sent to the connector by UCS", {
        actual: {
          statement_descriptor: requestData[auditFields.auditNameField],
          statement_descriptor_suffix: requestData[auditFields.auditSuffixField],
        },
        expected: billingDescriptor,
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    }
    await report.step("Retrieve the captured payment and descriptor", async () => {
      const response = await payments.retrievePayment(created.payment_id, { force_sync: false });
      await report.check("Retrieved descriptor and captured amount", {
        actual: {
          status: response.status, amount_received: response.amount_received,
          billing_descriptor: response.billing_descriptor,
        },
        expected: {
          status: "succeeded", amount_received: 6540, billing_descriptor: billingDescriptor,
        },
      }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    });
    await report.check("Recorded payment outcome", {
      actual: await databaseEvidence.readPayment(created.payment_id),
      expected: {
        gateway: "unified_connector_service", attemptStatus: "charged",
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});

test("No3DS automatic capture with shipping cost", async ({
  connector, customer, merchant, payments, databaseEvidence, report,
}) => {
  const browserInfo = createBrowserInfo();
  const payment = await report.step("Create the payment with a shipping cost", async () => {
    const response = await payments.createPayment("shipping-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      shipping_cost: 50,
      confirm: false,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard(connector.card) },
      customer_id: customer.id,
      billing: { address: createAddress(), email: customer.email },
      shipping: { address: createAddress({ line1: "2" }), email: customer.email },
      browser_info: browserInfo,
    }));
    expect(response).toMatchObject({ status: "requires_confirmation", amount: 6000, currency: "USD" });
    return response;
  });

  const capturedFields = {
    payment_id: payment.payment_id,
    status: "succeeded",
    amount: 6000,
    currency: "USD",
    shipping_cost: 50,
    net_amount: 6050,
    amount_received: 6050,
    connector: connector.id,
  };
  await report.step("Confirm and capture the payment with shipping", async () => {
    const response = await payments.confirmPayment("shipping-confirmation", payment.payment_id, {
      profile_id: merchant.profileId, browser_info: browserInfo, return_url: testReturnUrl,
    });
    expect(response).toMatchObject({
      ...capturedFields,
      merchant_id: merchant.merchantId,
      profile_id: merchant.profileId,
      merchant_connector_id: merchant.merchantConnectorId,
      customer_id: customer.id,
      capture_method: "automatic",
      authentication_type: "no_three_ds",
      error_code: null,
      error_message: null,
    });
  });
  await report.step("Retrieve the captured payment and shipping totals", async () => {
    const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
    expect(response).toMatchObject({ ...capturedFields, amount_capturable: 0 });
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
