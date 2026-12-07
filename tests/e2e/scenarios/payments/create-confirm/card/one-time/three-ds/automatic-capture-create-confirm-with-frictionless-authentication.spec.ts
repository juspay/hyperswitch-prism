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
    "Confirm a sandbox card payment, follow any browser handoff without shopper interaction, and verify automatic capture.",
  verifies:
    "Verify a successful charge with no pending action and connector evidence of frictionless authentication. Any browser handoff must finish without shopper approval.",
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
test(scenario.title, async ({ connector, merchant, payments, databaseEvidence, report, page }) => {
  const sandboxCard = connector.threeDsFrictionlessCard;
  if (!sandboxCard)
    throw new Error("Frictionless 3DS test card is not configured");

  const confirmed = await report.step("Confirm the sandbox card payment", () =>
    payments.createPayment(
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
    ),
  );

  const payment = confirmed.status === "requires_customer_action"
    ? await report.step("Follow the 3DS handoff without shopper interaction", async () => {
        const action = object(confirmed.next_action);
        const redirectUrl = action?.redirect_to_url;
        if (action?.type !== "redirect_to_url" || typeof redirectUrl !== "string" || !redirectUrl) {
          throw new Error("Expected a browser URL for the pending 3DS authentication");
        }
        await page.goto(redirectUrl);
        const merchantReturn = new URL(testReturnUrl);
        await expect(page).toHaveURL(
          url => url.origin === merchantReturn.origin && url.pathname === merchantReturn.pathname,
          { timeout: 30_000 },
        );
        return payments.retrievePayment(confirmed.payment_id, { force_sync: false });
      })
    : confirmed;

  await report.check(
    "Payment captured without shopper approval",
    {
      actual: {
        samePayment: payment.payment_id === confirmed.payment_id,
        status: payment.status,
        nextAction: payment.next_action === null ? null : typeof payment.next_action,
        connector: payment.connector,
        sameConnectorAccount: payment.merchant_connector_id === merchant.merchantConnectorId,
        amountReceived: payment.amount_received,
        captureMethod: payment.capture_method,
        errorCode: payment.error_code,
      },
      expected: {
        samePayment: true,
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

  const method = object(payment.payment_method_data);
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
