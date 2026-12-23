import { expect } from "@playwright/test";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createCustomer,
  createCustomerAcceptance,
} from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";
import { WALLET_PAYMENT_AMOUNT, WALLET_RECURRING_AMOUNT } from "../wallet-constants.js";
import { test, googlePayData } from "./google-pay-fixture.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Pre-decrypted Google Pay — CIT mandate setup then MIT recurring",
  description:
    "Create a customer-initiated Google Pay payment that establishes a reusable off-session mandate, then charge that mandate in a merchant-initiated recurring payment without resending wallet data.",
  verifies:
    "Verify the CIT setup payment succeeds with mandate references, the mandate is recorded as active and multi-use, and the MIT recurring charge succeeds for the same customer and mandate with a distinct payment reference.",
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
  connector, merchant, payments, googlePayPayload, report, databaseEvidence, expected,
}) => {
  const setupAmount = WALLET_PAYMENT_AMOUNT;
  const recurringAmount = WALLET_RECURRING_AMOUNT;
  const customer = createCustomer();
  const customerAcceptance = createCustomerAcceptance();

  const setupPayment = await report.step(
    "CIT: Create and confirm Google Pay mandate setup",
    async () => {
      const response = await payments.createPayment(
        "mandate-setup",
        request("payments/google-pay-mandate-payment.json", {
          amount: setupAmount,
          currency: "USD",
          profile_id: merchant.profileId,
          confirm: true,
          capture_method: "automatic",
          authentication_type: "no_three_ds",
          customer,
          email: customer.email,
          billing: { address: createAddress(), email: customer.email },
          browser_info: createBrowserInfo(),
          customer_acceptance: customerAcceptance,
          mandate_data: {
            customer_acceptance: customerAcceptance,
            mandate_type: { multi_use: null },
          },
          payment_method_data: googlePayData(googlePayPayload),
        }),
      );
      await report.check("CIT setup outcome", {
        actual: {
          status: response.status,
          amount: response.amount,
          amountReceived: response.amount_received,
          paymentMethod: response.payment_method,
          paymentMethodType: response.payment_method_type,
          connector: response.connector,
          setupFutureUsage: response.setup_future_usage,
          errorCode: response.error_code,
          mandateIdPresent: nonempty(response.mandate_id),
          connectorTransactionIdPresent: nonempty(response.connector_transaction_id),
        },
        expected: {
          status: "succeeded",
          amount: setupAmount,
          amountReceived: setupAmount,
          paymentMethod: "wallet",
          paymentMethodType: "google_pay",
          connector: connector.id,
          setupFutureUsage: "off_session",
          errorCode: null,
          mandateIdPresent: true,
          connectorTransactionIdPresent: true,
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
      return response;
    },
  );

  const mandateId = requiredString(setupPayment.mandate_id, "mandate_id");

  await report.step("Verify the recorded mandate", async () => {
    const recorded = await databaseEvidence.readMandate(mandateId);
    await report.check("Recorded mandate", {
      actual: recorded,
      expected: expected("recorded-mandate", {
        status: "active",
        type: "multi_use",
        connector: connector.id,
        connectorMandateIdPresent: true,
        paymentMethodIdPresent: true,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });

  const recurringPayment = await report.step(
    "MIT: Charge the mandate without resending wallet data",
    async () => {
      const response = await payments.createPayment(
        "recurring-payment",
        request("payments/google-pay-recurring-payment.json", {
          amount: recurringAmount,
          currency: "USD",
          profile_id: merchant.profileId,
          confirm: true,
          authentication_type: "no_three_ds",
          capture_method: "automatic",
          customer_id: customer.id,
          mandate_id: mandateId,
          off_session: true,
        }),
      );
      await report.check("MIT recurring outcome", {
        actual: {
          status: response.status,
          amount: response.amount,
          amountReceived: response.amount_received,
          connector: response.connector,
          mandateReused: response.mandate_id === mandateId,
          newPayment: response.payment_id !== setupPayment.payment_id,
          connectorTransactionIdPresent: nonempty(response.connector_transaction_id),
          errorCode: response.error_code,
        },
        expected: {
          status: "succeeded",
          amount: recurringAmount,
          amountReceived: recurringAmount,
          connector: connector.id,
          mandateReused: true,
          newPayment: true,
          connectorTransactionIdPresent: true,
          errorCode: null,
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
      return response;
    },
  );

  await report.step("Verify recorded recurring charge", async () => {
    const recorded = await databaseEvidence.readPayment(recurringPayment.payment_id);
    await report.check("Recorded recurring payment", {
      actual: recorded,
      expected: expected("recorded-recurring-payment", {
        gateway: "unified_connector_service",
        attemptStatus: "charged",
        connectorTransactionIdPresent: true,
        customerRecordExists: true,
      }),
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });
});

function nonempty(value: unknown): boolean {
  return typeof value === "string" && value.trim().length > 0;
}

function requiredString(value: unknown, field: string): string {
  if (!nonempty(value)) throw new Error(`Response must contain ${field}`);
  return value as string;
}
