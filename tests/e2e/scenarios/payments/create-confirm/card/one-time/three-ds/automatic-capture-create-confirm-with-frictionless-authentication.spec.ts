import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { request } from "../../../../../../framework/request.js";
import type { Json } from "../../../../../../framework/json.js";
import { scenarioFromFile } from "../../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  testReturnUrl,
} from "../../../../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "One-time card — frictionless 3DS and automatic capture",
  description:
    "Confirm a sandbox card payment that authenticates without shopper interaction and completes with automatic capture.",
  verifies:
    "Check that no redirect is required and that HS returns a successful charge with connector evidence of frictionless 3DS. A successful payment without authentication evidence does not pass.",
  requirements: {
    frictionlessThreeDs: true,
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
test(scenario.title, async ({ connector, merchant, payments, databaseEvidence, report }) => {
  const sandboxCard = connector.threeDsFrictionlessCard;
  if (!sandboxCard)
    throw new Error("Frictionless 3DS test card is not configured");

  const payment = await report.step(
    "Confirm and capture without a browser challenge",
    async () => {
      const response = await payments.createPayment(
        "frictionless-three-ds-payment",
        request("payments/card-payment.json", {
          profile_id: merchant.profileId,
          amount: 6000,
          currency: "USD",
          confirm: true,
          capture_method: "automatic",
          authentication_type: "three_ds",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: {
            card: createCard({ ...connector.card, ...sandboxCard }),
          },
          billing: { address: createAddress() },
          browser_info: createBrowserInfo(),
          return_url: testReturnUrl,
        }),
      );
      await report.check(
        "Payment captured without a shopper action",
        {
          actual: {
            status: response.status,
            nextAction:
              response.next_action === null
                ? null
                : typeof response.next_action,
            connector: response.connector,
            sameConnectorAccount:
              response.merchant_connector_id === merchant.merchantConnectorId,
            amountReceived: response.amount_received,
            captureMethod: response.capture_method,
            errorCode: response.error_code,
          },
          expected: {
            status: "succeeded",
            nextAction: null,
            connector: connector.id,
            sameConnectorAccount: true,
            amountReceived: 6000,
            captureMethod: "automatic",
            errorCode: null,
          },
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
      const method = object(response.payment_method_data);
      const authentication = object(object(method?.card)?.authentication_data);
      await report.check(
        "Connector confirmed frictionless authentication",
        {
          actual: {
            flow: authentication?.authentication_flow,
            result: authentication?.result,
          },
          expected: { flow: "frictionless", result: "authenticated" },
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
      return response;
    },
  );

  await report.step("Verify the recorded UCS payment", async () => {
    const recorded = await databaseEvidence.readPayment(payment.payment_id);
    await report.check(
      "Recorded frictionless 3DS payment",
      {
        actual: recorded,
        expected: {
          gateway: "unified_connector_service",
          attemptStatus: "charged",
          connectorTransactionIdPresent: true,
        },
      },
      ({ actual, expected }) => expect(actual).toMatchObject(expected),
    );
  });
});

function object(value: unknown): Json | undefined {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Json)
    : undefined;
}
