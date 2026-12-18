import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { scenarioFromFile } from "../../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createCustomerAcceptance,
  createReference,
  testReturnUrl,
} from "../../../../../../test-data/index.js";
import { request } from "../../../../../../framework/request.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Repeat a customer-initiated payment by resubmitting card data",
  description:
    "Save a card on the first payment with customer_acceptance, then resubmit full card data with customer_acceptance for a second on-session payment on the same customer.",
  verifies:
    "Verify both payments succeed for the same customer, the repeat uses full card data with customer_acceptance, and both UCS attempts retain processor references.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        {
          payment_method: "card",
          payment_method_types: [{ payment_method_type: "credit" }],
        },
      ],
    },
  },
});

test.use({ scenario });
test(scenario.title, async ({
  connector, merchant, customers, payments, databaseEvidence, report, expected,
}) => {
  const card = createCard(connector.card);
  const customer = createCustomer();
  const billing = { address: createAddress(), email: customer.email };
  const browserInfo = createBrowserInfo();
  const customerAcceptance = createCustomerAcceptance();
  const { id, ...contact } = customer;

  const createdCustomer = await report.step("Create the customer", async () => {
    const response = await customers.createCustomer({ customer_id: id, ...contact });
    expect(response.customer_id === id, "HS returned the requested customer ID").toBe(true);
    return response;
  });

  const initial = await report.step("Pay and save the card", async () => {
    const response = await payments.createPayment("save-card-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      amount: 6000,
      currency: "USD",
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card },
      setup_future_usage: "on_session",
      customer_acceptance: customerAcceptance,
      customer_id: createdCustomer.customer_id,
      billing,
      browser_info: browserInfo,
      description: "Synthetic saved-card initial payment",
      metadata: { operation: "save_card" },
      merchant_order_reference_id: createReference("order"),
      return_url: testReturnUrl,
    }));
    await report.check("Initial payment fields", {
      actual: select(response, [
        "status", "amount", "currency", "amount_received",
        "setup_future_usage", "customer_id", "connector", "error_code",
      ]),
      expected: expected("saved-card-initial-fields", {
        status: "succeeded",
        amount: 6000,
        currency: "USD",
        amount_received: 6000,
        setup_future_usage: "on_session",
        customer_id: createdCustomer.customer_id,
        connector: connector.id,
        error_code: null,
      }),
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    return response;
  });

  const repeated = await report.step("Repeat payment with full card data and customer_acceptance", async () => {
    const response = await payments.createPayment("repeat-card-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      amount: 4000,
      currency: "USD",
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card },
      setup_future_usage: "on_session",
      customer_acceptance: customerAcceptance,
      customer_id: createdCustomer.customer_id,
      billing,
      browser_info: browserInfo,
      description: "Synthetic saved-card repeat payment",
      metadata: { operation: "repeat_cit" },
      merchant_order_reference_id: createReference("order"),
      return_url: testReturnUrl,
    }));
    await report.check("Repeat payment fields", {
      actual: select(response, [
        "status", "amount", "currency", "amount_received",
        "customer_id", "connector", "error_code",
      ]),
      expected: expected("saved-card-repeat-fields", {
        status: "succeeded",
        amount: 4000,
        currency: "USD",
        amount_received: 4000,
        customer_id: createdCustomer.customer_id,
        connector: connector.id,
        error_code: null,
      }),
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    await report.check("Repeat is a new payment for the same customer", {
      actual: {
        isNewPayment: response.payment_id !== initial.payment_id,
        sameCustomer: response.customer_id === initial.customer_id,
      },
      expected: { isNewPayment: true, sameCustomer: true },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  for (const payment of [initial, repeated]) {
    const label = payment.payment_id === initial.payment_id ? "initial" : "repeat";
    await report.check(`Recorded ${label} payment`, {
      actual: await databaseEvidence.readPayment(payment.payment_id),
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "charged",
        connectorTransactionIdPresent: true,
        customerRecordExists: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  }
});

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map((field) => [field, response[field]]));
}
