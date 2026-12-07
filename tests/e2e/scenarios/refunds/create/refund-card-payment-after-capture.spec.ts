import { expect } from "@playwright/test";
import { ucsAuditAvailable } from "../../../framework/evidence/ucs-audit.js";
import { test } from "../../../framework/fixtures.js";
import { completeThreeDsChallenge } from "../../../framework/browser/three-ds/challenge.js";
import { createAddress, createBrowserInfo, createCard, testReturnUrl } from "../../../test-data/index.js";
import { scenarioFromFile } from "../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Full and partial card refunds after capture",
  description: "Refund browser 3DS automatic captures and manual captures with or without browser authentication. A full refund uses the captured amount, including when the capture was partial.",
  verifies: "Verify authorization and capture, refund amount and status, the recorded processor refund reference, and a correlated UCS refund call.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [{
        payment_method: "card",
        payment_method_types: [{ payment_method_type: "credit" }],
      }],
    },
  },
});

test.use({ scenario });
test.skip(
  ({ connector }) => !connector.sandboxCardChecks?.synchronousRefund,
  "This journey verifies a completed refund during the request",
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
      ({ connector }) => capture.threeDs && !connector.threeDsChallenge?.card,
      "The sandbox has no configured browser challenge card",
    );
    test.skip(
      ({ connector }) => capture.manual && !connector.sandboxCardChecks?.synchronousCapture,
      "The refund requires the capture to complete during the request",
    );
    for (const refund of [
      { title: "Full", amount: capture.amount },
      { title: "Partial", amount: 1000 },
    ]) {
      test(`${refund.title} refund after ${capture.title}`, async ({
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
            amount: refund.amount,
          });
          await report.check("Card refund outcome", {
            actual: {
              payment_id: response.payment_id, amount: response.amount,
              currency: response.currency, status: response.status,
            },
            expected: {
              payment_id: payment.payment_id, amount: refund.amount,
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
    }
  });
}
