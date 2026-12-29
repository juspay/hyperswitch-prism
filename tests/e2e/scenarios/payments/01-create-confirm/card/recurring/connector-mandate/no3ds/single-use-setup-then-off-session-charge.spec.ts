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
  title: "Set up and charge a single-use card mandate",
  description:
    "Capture a No3DS card payment with a single-use mandate, then charge the allowed amount off-session using the returned mandate ID.",
  verifies:
    "Verify the setup and first off-session charge succeed, and check that HS records the mandate as single-use when database evidence is available.",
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
  const amount = 6000;
  const currency = "USD";
  const customerAcceptance = createCustomerAcceptance();
  const setup = await report.step("Pay and establish a single-use mandate", async () => {
    const response = await payments.createPayment("single-use-mandate-setup", request("payments/card-mandate-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount,
      currency,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
      customer_acceptance: customerAcceptance,
      mandate_data: {
        customer_acceptance: customerAcceptance,
        mandate_type: { single_use: { amount, currency } },
      },
    }));
    await report.check("Single-use mandate setup payment", {
      actual: {
        status: response.status,
        received: response.amount_received,
        capturable: response.amount_capturable,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
        mandatePresent: typeof response.mandate_id === "string" && response.mandate_id.length > 0,
      },
      expected: {
        status: "succeeded", received: amount, capturable: 0,
        connector: connector.id, customerMatches: true, mandatePresent: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  const mandateId = setup.mandate_id;
  if (typeof mandateId !== "string" || mandateId.length === 0) {
    throw new Error("Single-use setup must return a mandate ID for the off-session payment.");
  }

  await report.check("Recorded single-use mandate is ready", {
    actual: await databaseEvidence.readMandate(mandateId),
    expected: {
      status: "active",
      type: "single_use",
      connector: connector.id,
      connectorMandateIdPresent: true,
      paymentMethodIdPresent: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));

  const recurring = await report.step("Charge the single-use mandate off-session", async () => {
    const response = await payments.createPayment("single-use-mandate-charge", request("payments/card-recurring-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount,
      currency,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      off_session: true,
      mandate_id: mandateId,
    }));
    await report.check("Off-session mandate payment", {
      actual: {
        status: response.status,
        received: response.amount_received,
        capturable: response.amount_capturable,
        connector: response.connector,
        customerMatches: response.customer_id === customer.id,
        mandateMatches: response.mandate_id === mandateId,
        distinctPayment: response.payment_id !== setup.payment_id,
        errorCode: response.error_code,
      },
      expected: {
        status: "succeeded", received: amount, capturable: 0,
        connector: connector.id, customerMatches: true, mandateMatches: true,
        distinctPayment: true, errorCode: null,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return response;
  });

  await report.check("Recorded off-session payment", {
    actual: await databaseEvidence.readPayment(recurring.payment_id),
    expected: {
      gateway: "unified_connector_service",
      attemptStatus: "charged",
      connectorTransactionIdPresent: true,
      customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
});
