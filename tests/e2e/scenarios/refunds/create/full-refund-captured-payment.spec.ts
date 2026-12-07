import { expect } from "@playwright/test";
import { completeThreeDsChallenge } from "../../../framework/browser/three-ds/challenge.js";
import { ucsAuditAvailable } from "../../../framework/evidence/ucs-audit.js";
import { test } from "../../../framework/fixtures.js";
import { request } from "../../../framework/request.js";
import { scenarioFromFile } from "../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createOrderItem,
  createReference,
  testReturnUrl,
} from "../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Submit a full refund for a captured No3DS card payment",
  description:
    "Create an automatically captured payment, submit a full refund, and verify the accepted asynchronous refund recorded by HS. Where supported, also refund a browser-authenticated or manually captured payment.",
  verifies:
    "Verify payment capture, refund identity and amount, exact submission status, processor refund reference and the recorded refund-to-payment relationship.",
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
    const billingAddress = createAddress();
    const shippingAddress = createAddress({ line1: "2" });
    const customer = createCustomer();
    const phone = {
      number: customer.phone,
      country_code: customer.phone_country_code,
    };
    const metadata = { order_type: "one_time", operation: "full_refund" };
    const description = "Synthetic order for full refund";
    const orderReference = createReference("order");
    const orderDetails = [createOrderItem({ quantity: 2, amount: 3000 })];
    const browserInfo = createBrowserInfo();

    const payment = await report.step(
      "Create an automatically captured payment",
      async () => {
        const response = await payments.createPayment(
          "initial-payment",
          request("payments/card-payment.json", {
            profile_id: merchant.profileId,
            confirm: true,
            authentication_type: "no_three_ds",
            capture_method: "automatic",
            payment_method_data: { card: createCard(connector.card) },
            billing: { address: billingAddress, phone, email: customer.email },
            shipping: { address: shippingAddress, phone, email: customer.email },
            browser_info: browserInfo,
            customer,
            description,
            metadata,
            merchant_order_reference_id: orderReference,
            order_details: orderDetails,
          }),
        );
        const expectedPayment = expected("payment-fields", {
          status: "succeeded",
          amount: 6000,
          currency: "USD",
          amount_capturable: 0,
          amount_received: 6000,
          capture_method: "automatic",
          connector: connector.id,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          merchant_connector_id: merchant.merchantConnectorId,
          error_code: null,
          error_message: null,
        });
        await report.check(
          "Captured payment response",
          {
            actual: Object.fromEntries(
              Object.keys(expectedPayment).map((field) => [
                field,
                response[field],
              ]),
            ),
            expected: expectedPayment,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        return response;
      },
    );

    const refund = await report.step("Create the full refund", async () => {
      const response = await refunds.createRefund(
        "full-refund",
        request("refunds/create.json", {
          payment_id: payment.payment_id,
          reason: "CUSTOMER REQUEST",
        }),
      );
      const expectedRefund = expected("refund-submission-fields", {
        status: "succeeded",
        amount: 6000,
        currency: "USD",
        payment_id: payment.payment_id,
        error_code: null,
        error_message: null,
      });
      await report.check(
        "Refund submission response",
        {
          actual: Object.fromEntries(
            Object.keys(expectedRefund).map((field) => [
              field,
              response[field],
            ]),
          ),
          expected: expectedRefund,
        },
        ({ actual, expected }) => expect(actual).toMatchObject(expected),
      );
      await report.check(
        "Generated refund reference",
        {
          actual: response.refund_id.trim().length > 0,
          expected: true,
        },
        ({ actual, expected }) => expect(actual).toBe(expected),
      );
      return response;
    });

    await report.step("Verify recorded refund", async () => {
      const recorded = await databaseEvidence.readRefund(
        refund.refund_id,
        payment.payment_id,
      );
      await report.check(
        "Recorded refund outcome",
        {
          actual: recorded,
          expected: expected("refund-recorded-outcome", {
            status: "success",
            connectorRefundIdPresent: true,
            paymentIdMatches: true,
          }),
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  },
);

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

    test(`Full refund after ${capture.title}`, async ({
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
          amount: capture.amount,
        });
        await report.check("Card refund outcome", {
          actual: {
            payment_id: response.payment_id, amount: response.amount,
            currency: response.currency, status: response.status,
          },
          expected: {
            payment_id: payment.payment_id, amount: capture.amount,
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
