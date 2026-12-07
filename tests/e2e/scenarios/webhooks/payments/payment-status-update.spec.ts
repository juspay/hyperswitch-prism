import { expect } from "@playwright/test";
import { test } from "../../../framework/fixtures.js";
import { scenarioFromFile } from "../../catalog.js";
import { request } from "../../../framework/request.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  testReturnUrl,
} from "../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title:
    "Signed payment webhook — only the verified event marks the payment failed",
  description:
    "Start a real sandbox payment that requires customer action. Replay synthetic failure events into HS without completing the challenge. This tests incoming webhook handling, not delivery by the processor.",
  verifies:
    "An invalid signature cannot apply the synthetic failure. A valid signature updates the same payment to failed with the simulated decline.",
  requirements: {
    signedPaymentWebhook: true,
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
  async ({ connector, merchant, payments, webhooks, report }) => {
    const challenge = connector.threeDsChallenge;
    if (!challenge)
      throw new Error("Webhook replay requires a sandbox challenge card");

    const payment = await report.step(
      "Start a real payment and leave the challenge open",
      async () => {
        const response = await payments.createPayment(
          "payment-awaiting-challenge",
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
              card: createCard({ ...connector.card, ...challenge.card }),
            },
            billing: { address: createAddress() },
            browser_info: createBrowserInfo(),
            return_url: testReturnUrl,
          }),
        );
        expect(response.status).toBe("requires_customer_action");
        expect(response.connector).toBe(connector.id);
        expect(
          response.merchant_connector_id === merchant.merchantConnectorId,
        ).toBe(true);
        return response;
      },
    );

    await report.step(
      "Replay the failure with an invalid signature",
      async () => {
        const status = await webhooks.replayPaymentFailure(payment, "invalid");
        // HS may acknowledge the notification and perform its own trusted sync
        // rather than use the unverified payload.
        expect([200, 400, 401, 403]).toContain(status);
        const current = await payments.retrievePayment(payment.payment_id, {
          force_sync: false,
        });
        expect(current.status).toBe("requires_customer_action");
      },
    );

    await report.step("Replay the failure with a valid signature", async () => {
      expect(await webhooks.replayPaymentFailure(payment, "valid")).toBe(200);
      const failed = await payments.retrievePayment(payment.payment_id, {
        force_sync: false,
      });
      await report.check(
        "Verified event updated the original payment",
        {
          actual: {
            samePayment: failed.payment_id === payment.payment_id,
            status: failed.status,
            declineCode: failed.error_code,
          },
          expected: {
            samePayment: true,
            status: "failed",
            declineCode: "card_declined",
          },
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  },
);
