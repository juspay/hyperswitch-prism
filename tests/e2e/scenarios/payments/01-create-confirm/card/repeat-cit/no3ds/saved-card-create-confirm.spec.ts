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
  title: "Repeat a customer-initiated payment with a saved card",
  description:
    "Create and retrieve a customer through the customer API, pay and save a card for that customer, then use its saved token for a second on-session payment without resending PAN data.",
  verifies:
    "Verify customer details persist, both payments use that customer and succeed, the repeat request uses the saved token, and both UCS attempts retain processor references.",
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
test(
  scenario.title,
  async ({
    connector,
    merchant,
    customers,
    payments,
    paymentMethods,
    databaseEvidence,
    report,
    expected,
  }) => {
    const card = createCard(connector.card);
    const customer = createCustomer();
    const billing = { address: createAddress(), email: customer.email };
    const browserInfo = createBrowserInfo();
    const { id, ...contact } = customer;
    const createdCustomer = await report.step(
      "Create the customer through HS",
      async () => {
        const response = await customers.createCustomer({
          customer_id: id,
          ...contact,
        });
        expect(
          response.customer_id === id,
          "HS returned the requested customer ID",
        ).toBe(true);
        return response;
      },
    );
    await report.step("Retrieve and verify the created customer", async () => {
      const response = await customers.retrieveCustomer(
        createdCustomer.customer_id,
      );
      expect(
        response.customer_id === createdCustomer.customer_id,
        "Retrieved the same customer",
      ).toBe(true);
      for (const field of [
        "name",
        "email",
        "phone",
        "phone_country_code",
      ] as const) {
        expect(response[field], `Retrieved customer ${field}`).toBe(
          contact[field],
        );
      }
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
        customer_acceptance: createCustomerAcceptance(),
        customer_id: createdCustomer.customer_id,
        billing,
        browser_info: browserInfo,
        description: "Synthetic saved-card initial payment",
        metadata: { operation: "save_card" },
        merchant_order_reference_id: createReference("order"),
        return_url: testReturnUrl,
      }));
      await report.check(
        "Saved-card initial payment fields",
        {
          actual: select(response, [
            "status",
            "amount",
            "currency",
            "amount_received",
            "setup_future_usage",
            "customer_id",
            "connector",
            "error_code",
            "error_message",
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
            error_message: null,
          }),
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      return response;
    });

    const paymentToken = await report.step(
      "Read the customer saved payment method",
      async () => {
        const response = await paymentMethods.listSavedForCustomer(
          createdCustomer.customer_id,
        );
        const methods = response.customer_payment_methods;
        const first = Array.isArray(methods) ? methods[0] : undefined;
        const token = objectStringField(first, "payment_token");
        await report.check(
          "Saved payment method is available",
          {
            actual: {
              methodCountPositive: Array.isArray(methods) && methods.length > 0,
              paymentTokenPresent: token.length > 0,
              paymentMethodIdPresent:
                objectStringField(first, "payment_method_id").length > 0,
            },
            expected: {
              methodCountPositive: true,
              paymentTokenPresent: true,
              paymentMethodIdPresent: true,
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return token;
      },
    );

    const repeatIntent = await report.step(
      "Create the repeat payment intent",
      async () => {
        const response = await payments.createPayment("repeat-payment-intent", request("payments/card-payment.json", {
          profile_id: merchant.profileId,
          amount: 4000,
          currency: "USD",
          confirm: false,
          payment_method: null,
          payment_method_type: null,
          authentication_type: "no_three_ds",
          capture_method: "automatic",
          customer_id: createdCustomer.customer_id,
          description: "Synthetic saved-card repeat payment",
          merchant_order_reference_id: createReference("order"),
          return_url: testReturnUrl,
        }));
        expect(response).toMatchObject({
          status: "requires_payment_method", amount: 4000, currency: "USD",
          customer_id: createdCustomer.customer_id,
        });
        return response;
      },
    );

    const repeated = await report.step(
      "Confirm with the saved payment token",
      () =>
        payments.confirmPayment(
          "repeat-payment-with-saved-card",
          repeatIntent.payment_id,
          {
            payment_method: "card",
            payment_method_type: "credit",
            payment_token: paymentToken,
            card_cvc: card.card_cvc,
            billing,
            browser_info: browserInfo,
            return_url: testReturnUrl,
          },
        ),
    );
    await report.check(
      "Saved-card repeat payment fields",
      {
        actual: select(repeated, [
          "payment_id",
          "status",
          "amount",
          "currency",
          "amount_received",
          "customer_id",
          "connector",
          "error_code",
          "error_message",
        ]),
        expected: expected("saved-card-repeat-fields", {
          payment_id: repeatIntent.payment_id,
          status: "succeeded",
          amount: 4000,
          currency: "USD",
          amount_received: 4000,
          customer_id: createdCustomer.customer_id,
          connector: connector.id,
          error_code: null,
          error_message: null,
        }),
      },
      ({ actual, expected }) => expect(actual).toMatchObject(expected),
    );

    for (const payment of [initial, repeated]) {
      const recorded = await databaseEvidence.readPayment(payment.payment_id);
      await report.check(
        `Recorded saved-card payment ${payment.payment_id === initial.payment_id ? "initial" : "repeat"}`,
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
    }
  },
);

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map((field) => [field, response[field]]));
}

function objectStringField(value: unknown, field: string): string {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    return "";
  }
  const item = (value as Record<string, unknown>)[field];
  return typeof item === "string" ? item : "";
}
