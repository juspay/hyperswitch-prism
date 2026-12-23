import { expect } from "@playwright/test";
import { test } from "../../../../../../../framework/fixtures.js";
import { request } from "../../../../../../../framework/request.js";
import {
  createAddress,
  createCard,
  createCustomerAcceptance,
} from "../../../../../../../test-data/index.js";
import { scenarioFromFile } from "../../../../../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Verify a card without a charge, then pay off-session by payment method ID",
  description:
    "Create a zero-amount payment intent, confirm explicit card mandate setup, and use its payment method ID for an off-session card payment.",
  verifies:
    "Verify setup succeeds without capturing funds, and a distinct off-session payment uses the same saved payment method and customer through UCS.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test(scenario.title, async ({
  connector, customer, merchant, payments, databaseEvidence, report,
}) => {
  const intent = await report.step("Create a zero-amount payment intent", async () => {
    const response = await payments.createPayment("zero-amount-intent", request("payments/card-recurring-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: 0,
      confirm: false,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      setup_future_usage: "off_session",
    }));
    await report.check("Zero-amount intent", {
      actual: { status: response.status, amount: response.amount },
      expected: { status: "requires_payment_method", amount: 0 },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  const billing = { address: createAddress(), email: customer.email };
  const paymentMethodId = await report.step("Verify the card and save it for off-session use", async () => {
    const response = await payments.confirmPayment("confirm-mandate-setup", intent.payment_id, {
      payment_type: "setup_mandate",
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card: createCard(connector.card) },
      customer_acceptance: createCustomerAcceptance(),
      setup_future_usage: "off_session",
      billing,
    });
    const savedMethod = response.payment_method_id;
    await report.check("Card verification and saved method", {
      actual: {
        status: response.status,
        paymentMatches: response.payment_id === intent.payment_id,
        amount: response.amount,
        capturable: response.amount_capturable,
        received: response.amount_received === null ? 0 : response.amount_received,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
        futureUsage: response.setup_future_usage,
        savedMethodPresent: typeof savedMethod === "string" && savedMethod.length > 0,
      },
      expected: {
        status: "succeeded",
        paymentMatches: true,
        amount: 0,
        capturable: 0,
        received: 0,
        connector: connector.id,
        customerMatches: true,
        futureUsage: "off_session",
        savedMethodPresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    if (typeof savedMethod !== "string" || savedMethod.length === 0) {
      throw new Error("Card verification must return a payment method ID for the recurring payment.");
    }
    return savedMethod;
  });

  const recurring = await report.step("Charge the saved card off-session by payment method ID", async () => {
    const response = await payments.createPayment("recurring-payment", request("payments/card-recurring-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: 6000,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      confirm: true,
      off_session: true,
      recurring_details: { type: "payment_method_id", data: paymentMethodId },
      billing,
    }));
    await report.check("Off-session card payment", {
      actual: {
        status: response.status,
        received: response.amount_received,
        currency: response.currency,
        capturable: response.amount_capturable,
        method: response.payment_method,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
        paymentMethodMatches: response.payment_method_id === paymentMethodId,
        distinctPayment: response.payment_id !== intent.payment_id,
        errorCode: response.error_code,
      },
      expected: {
        status: "succeeded", received: 6000, currency: "USD", capturable: 0,
        method: "card", connector: connector.id, customerMatches: true,
        paymentMethodMatches: true, distinctPayment: true, errorCode: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.check("Recorded recurring card payment", {
    actual: await databaseEvidence.readPayment(recurring.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
