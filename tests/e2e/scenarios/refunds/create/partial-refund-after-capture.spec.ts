import { expect } from "@playwright/test";
import { completeThreeDsChallenge } from "../../../framework/browser/three-ds/challenge.js";
import { ucsAuditAvailable } from "../../../framework/evidence/ucs-audit.js";
import { test } from "../../../framework/fixtures.js";
import { scenarioFromFile } from "../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createReference,
  testReturnUrl,
} from "../../../test-data/index.js";
import { request } from "../../../framework/request.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Partially refund a captured No3DS card payment",
  description:
    "Capture a 6000-unit payment, refund 2500 units, and preserve the remaining captured amount. Where supported, also partially refund a browser-authenticated or manually captured payment.",
  verifies:
    "Verify the captured payment, exact partial-refund amount and identity, processor refund reference, and recorded refund relationship. Verify a force-sync processor call when the connector supports it.",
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
  async ({ connector, merchant, payments, refunds, databaseEvidence, report, expected }) => {
    const customer = createCustomer();
    const payment = await report.step("Capture the payment", async () => {
      const response = await payments.createPayment("partial-refund-payment", request("payments/card-payment.json", {
        profile_id: merchant.profileId,
        amount: 6000,
        currency: "USD",
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard(connector.card) },
        billing: { address: createAddress(), email: customer.email },
        browser_info: createBrowserInfo(),
        customer,
        description: "Synthetic order for partial refund",
        metadata: { operation: "partial_refund" },
        merchant_order_reference_id: createReference("order"),
        return_url: testReturnUrl,
      }));
      await report.check(
        "Partial-refund payment fields",
        {
          actual: select(response, [
            "status",
            "amount",
            "currency",
            "amount_capturable",
            "amount_received",
            "capture_method",
            "connector",
            "error_code",
            "error_message",
          ]),
          expected: expected("partial-refund-payment-fields", {
            status: "succeeded",
            amount: 6000,
            currency: "USD",
            amount_capturable: 0,
            amount_received: 6000,
            capture_method: "automatic",
            connector: connector.id,
            error_code: null,
            error_message: null,
          }),
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      return response;
    });

    const refund = await report.step("Refund part of the payment", async () => {
      const response = await refunds.createRefund("partial-refund", request("refunds/create.json", {
        payment_id: payment.payment_id,
        amount: 2500,
        reason: "PARTIAL CUSTOMER REFUND",
      }));
      await report.check(
        "Partial-refund submission fields",
        {
          actual: select(response, [
            "status",
            "amount",
            "currency",
            "payment_id",
            "error_code",
            "error_message",
          ]),
          expected: expected("partial-refund-submission-fields", {
            status: "succeeded",
            amount: 2500,
            currency: "USD",
            payment_id: payment.payment_id,
            error_code: null,
            error_message: null,
          }),
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      return response;
    });

    const recorded = await databaseEvidence.readRefund(
      refund.refund_id,
      payment.payment_id,
    );
    await report.check(
      "Recorded partial-refund outcome",
      {
        actual: recorded,
        expected: expected("partial-refund-recorded-outcome", {
          status: "success",
          connectorRefundIdPresent: true,
          paymentIdMatches: true,
        }),
      },
      ({ actual, expected }) => expect(actual).toEqual(expected),
    );
  },
);

function select(response: Record<string, unknown>, fields: string[]) {
  return Object.fromEntries(fields.map((field) => [field, response[field]]));
}

const captures = [
  { title: "3DS automatic capture", threeDs: true, manual: false, amount: 6000 },
  { title: "Non-3DS manual full capture", threeDs: false, manual: true, amount: 6000 },
  { title: "Non-3DS manual partial capture", threeDs: false, manual: true, amount: 2000 },
  { title: "3DS manual full capture", threeDs: true, manual: true, amount: 6000 },
  { title: "3DS manual partial capture", threeDs: true, manual: true, amount: 2000 },
] as const;

for (const capture of captures) {
  test.describe(() => {
    test.skip(
      ({ connector }) => !connector.sandboxCardChecks?.synchronousRefund,
      "This journey verifies a completed refund during the request",
    );
    test.skip(
      ({ connector }) => capture.threeDs && !connector.threeDsChallenge?.card,
      "The sandbox has no configured browser challenge card",
    );
    test.skip(
      ({ connector }) => capture.manual && !connector.sandboxCardChecks?.synchronousCapture,
      "The refund requires the capture to complete during the request",
    );

    test(`Partial refund after ${capture.title}`, async ({
      connector, customer, merchant, payments, refunds, databaseEvidence, report, page,
    }, info) => {
      const payment = await report.step("Create and confirm the card payment", async () => {
        const response = await payments.createPayment("refund-payment", {
          profile_id: merchant.profileId,
          customer_id: customer.id,
          amount: 6000,
          currency: "USD",
          confirm: true,
          authentication_type: capture.threeDs ? "three_ds" : "no_three_ds",
          capture_method: capture.manual ? "manual" : "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: { card: createCard({ ...connector.card, ...(capture.threeDs ? connector.threeDsChallenge?.card : {}) }) },
          billing: { address: createAddress(), email: customer.email },
          browser_info: createBrowserInfo(),
          return_url: testReturnUrl,
        });
        expect(response.status).toBe(
          capture.threeDs ? "requires_customer_action" : "requires_capture",
        );
        expect(response.customer_id).toBe(customer.id);
        return response;
      });

      if (capture.threeDs) {
        await report.step("Complete the browser 3DS challenge", async () => {
          const action = payment.next_action;
          if (!connector.threeDsChallenge || !connector.threeDsChallenge.card ||
              typeof action !== "object" || action === null ||
              !("redirect_to_url" in action) || typeof action.redirect_to_url !== "string") {
            throw new Error("Expected a 3DS browser challenge");
          }
          await page.goto(action.redirect_to_url);
          await completeThreeDsChallenge(page, connector.threeDsChallenge);
          await page.waitForURL(url => url.origin === new URL(testReturnUrl).origin, { timeout: 90_000 });
        });
      }

      if (capture.manual) {
        await report.step("Retrieve the authorization and capture it", async () => {
          const authorized = await payments.retrievePayment(payment.payment_id, { force_sync: false });
          expect(authorized.status).toBe("requires_capture");
          expect(authorized.amount_capturable).toBe(6000);
          const response = await payments.capturePayment("capture-before-refund", payment.payment_id, {
            amount_to_capture: capture.amount,
          });
          expect(response.status).toBe(capture.amount === 6000 ? "succeeded" : "partially_captured");
          expect(response.amount_received).toBe(capture.amount);
        });
      }

      await report.step("Verify the captured amount and UCS gateway", async () => {
        const paid = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        expect(paid.amount_received).toBe(capture.amount);
        expect(paid.amount_capturable).toBe(0);
        expect(paid.status).toBe(capture.amount === 6000 ? "succeeded" : "partially_captured");
        await report.check("Recorded payment outcome", {
          actual: await databaseEvidence.readPayment(payment.payment_id),
          expected: {
            gateway: "unified_connector_service",
            attemptStatus: capture.amount === 6000 ? "charged" : "partial_charged",
          },
        }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
      });

      const submitted = await report.step("Refund the captured card payment", async () => {
        const response = await refunds.createRefund("card-refund", {
          payment_id: payment.payment_id,
          amount: 1000,
        });
        await report.check("Card refund outcome", {
          actual: {
            payment_id: response.payment_id, amount: response.amount,
            currency: response.currency, status: response.status,
          },
          expected: {
            payment_id: payment.payment_id, amount: 1000,
            currency: "USD", status: "succeeded",
          },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
        return response;
      });

      await report.step("Verify the recorded refund", async () => {
        const recorded = await databaseEvidence.readRefund(submitted.refund_id, payment.payment_id);
        await report.check("Recorded card refund", {
          actual: recorded,
          expected: { status: "success", connectorRefundIdPresent: true, paymentIdMatches: true },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
        if (ucsAuditAvailable()) {
          expect(info.attachments.some(({ name }) =>
            name === "POST /refunds / Refund / ConnectorCall",
          ), "UCS sent the refund to the connector").toBe(true);
        }
      });
    });
  });
}

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.sandboxCardChecks?.refundSync,
    "The sandbox has no validated force-sync flow for card refunds",
  );

  test("Force-sync a card refund through UCS", async ({
    connector, customer, merchant, payments, refunds, databaseEvidence, report,
  }, info) => {
    const payment = await report.step("Capture a card payment", async () => {
      const response = await payments.createPayment("refund-payment", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        amount: 6000,
        currency: "USD",
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard(connector.card) },
        billing: { address: createAddress(), email: customer.email },
      });
      expect(response).toMatchObject({
        status: "succeeded", amount_received: 6000, customer_id: customer.id,
      });
      return response;
    });
    const refund = await report.step("Submit a partial refund", () =>
      refunds.createRefund("refund-to-sync", { payment_id: payment.payment_id, amount: 2000 }),
    );
    await report.step("Force-sync the refund", async () => {
      // HS normally serves terminal refunds from storage. This flag requests
      // a connector read even when the connector has already returned success.
      const response = await refunds.retrieveRefund(refund.refund_id, {
        force_sync: true,
        all_keys_required: true,
      });
      await report.check("Refund sync outcome", {
        actual: {
          refund_id: response.refund_id, payment_id: response.payment_id,
          amount: response.amount, status: response.status,
        },
        expected: {
          refund_id: refund.refund_id, payment_id: payment.payment_id,
          amount: 2000, status: "succeeded",
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    });
    if (ucsAuditAvailable()) {
      expect(info.attachments.map(({ name }) => name)).toContain(
        `GET /refunds/${refund.refund_id} / Rsync / ConnectorCall`,
      );
    }
    await report.check("Recorded refund outcome", {
      actual: await databaseEvidence.readRefund(refund.refund_id, payment.payment_id),
      expected: {
        status: "success", connectorRefundIdPresent: true, paymentIdMatches: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });
});
