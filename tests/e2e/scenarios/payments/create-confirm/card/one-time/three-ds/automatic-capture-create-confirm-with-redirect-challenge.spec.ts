import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { scenarioFromFile } from "../../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createOrderItem,
  createReference,
  testReturnUrl,
} from "../../../../../../test-data/index.js";
import type { Json } from "../../../../../../framework/json.js";
import {
  challengeActionLabel,
  completeThreeDsChallenge,
} from "../../../../../../framework/browser/three-ds/challenge.js";
import { request } from "../../../../../../framework/request.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "One-time card — 3DS redirect challenge and automatic capture",
  description:
    "Create and confirm a customer-present 3DS card payment, complete the processor-hosted browser challenge, then verify the payment finishes with automatic capture.",
  verifies:
    "Verify the exact customer-action precondition and redirect action, successful browser authentication, final charged response, payment identity, ownership, amounts and recorded UCS outcome.",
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
  async ({ connector, merchant, payments, databaseEvidence, report, expected, page }) => {
    const challenge = connector.threeDsChallenge;
    if (!challenge) {
      throw new Error(
        "Connector must configure a synthetic 3DS challenge before enabling this scenario",
      );
    }
    const billingAddress = createAddress();
    const shippingAddress = createAddress({ line1: "2" });
    const customer = createCustomer();
    const phone = {
      number: customer.phone,
      country_code: customer.phone_country_code,
    };
    const browserInfo = createBrowserInfo();
    const metadata = { order_type: "one_time", authentication: "three_ds" };
    const description = "Synthetic 3DS order";
    const orderReference = createReference("order");
    const orderDetails = [createOrderItem({ quantity: 2, amount: 3000 })];

    const payment = await report.step(
      "Create and confirm the 3DS payment",
      async () => {
        const response = await payments.createPayment("three-ds-payment", request("payments/card-payment.json", {
          profile_id: merchant.profileId,
          amount: 6000,
          currency: "USD",
          confirm: true,
          authentication_type: "three_ds",
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: {
            card: createCard({ ...connector.card, ...challenge.card }),
          },
          billing: {
            address: billingAddress,
            phone,
            email: customer.email,
          },
          shipping: {
            address: shippingAddress,
            phone,
            email: customer.email,
          },
          browser_info: browserInfo,
          customer,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
          order_details: orderDetails,
          return_url: testReturnUrl,
        }));
        const expectedPreChallenge = expected("pre-challenge-fields", {
          status: "requires_customer_action",
          error_code: null,
          error_message: null,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          connector: connector.id,
          merchant_connector_id: merchant.merchantConnectorId,
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          authentication_type: "three_ds",
          amount: 6000,
          net_amount: 6000,
          amount_capturable: 6000,
          currency: "USD",
          amount_received: null,
          setup_future_usage: null,
          mandate_id: null,
          attempt_count: 1,
          customer_id: customer.id,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
        });
        await report.check(
          "Pre-challenge payment fields",
          {
            actual: Object.fromEntries(
              Object.keys(expectedPreChallenge).map((field) => [
                field,
                response[field],
              ]),
            ),
            expected: expectedPreChallenge,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        await report.check(
          "Pre-challenge customer and order details",
          {
            actual: {
              billing: response.billing,
              shipping: response.shipping,
              customer: response.customer,
              browser_info: response.browser_info,
              order_details: response.order_details,
            },
            expected: expected("pre-challenge-customer-and-order-details", {
              billing: {
                address: billingAddress,
                phone,
                email: customer.email,
              },
              shipping: {
                address: shippingAddress,
                phone,
                email: customer.email,
              },
              customer,
              browser_info: browserInfo,
              order_details: orderDetails,
            }),
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        await report.check(
          "Pre-challenge return URL",
          {
            actual:
              typeof response.return_url === "string"
                ? new URL(response.return_url).href
                : null,
            expected: new URL(testReturnUrl).href,
          },
          ({ actual, expected }) => expect(actual).toBe(expected),
        );
        await report.check(
          "3DS redirect action",
          {
            actual: {
              nextActionPresent: isObject(response.next_action),
              actionType: isObject(response.next_action)
                ? response.next_action.type
                : null,
              redirectUrlPresent: nonempty(redirectUrl(response)),
            },
            expected: {
              nextActionPresent: true,
              actionType: "redirect_to_url",
              redirectUrlPresent: true,
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return response;
      },
    );

    await report.step("Open the 3DS action returned by HS", async () => {
      await page.goto(requiredRedirectUrl(payment));
    });
    await report.step(challengeActionLabel(challenge), () =>
      completeThreeDsChallenge(page, challenge),
    );
    await report.step(
      "Verify the shopper returns to the merchant",
      async () => {
        const target = new URL(testReturnUrl);
        await expect(page).toHaveURL(
          (url) =>
            url.origin === target.origin && url.pathname === target.pathname,
        );
      },
    );

    const completed = await report.step(
      "Retrieve the completed 3DS payment",
      async () => {
        const response = await payments.retrievePayment(payment.payment_id, {
          force_sync: false,
        });
        const expectedCompleted = expected("completed-three-ds-fields", {
          status: "succeeded",
          error_code: null,
          error_message: null,
          error_details: null,
          issuer_error_code: null,
          issuer_error_message: null,
          merchant_id: merchant.merchantId,
          profile_id: merchant.profileId,
          connector: connector.id,
          merchant_connector_id: merchant.merchantConnectorId,
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          authentication_type: "three_ds",
          amount: 6000,
          net_amount: 6000,
          amount_capturable: 0,
          currency: "USD",
          amount_received: 6000,
          setup_future_usage: null,
          next_action: null,
          mandate_id: null,
          attempt_count: 1,
          customer_id: customer.id,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
        });
        await report.check(
          "Completed 3DS payment fields",
          {
            actual: Object.fromEntries(
              Object.keys(expectedCompleted).map((field) => [
                field,
                response[field],
              ]),
            ),
            expected: expectedCompleted,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        await report.check(
          "Completed 3DS payment references",
          {
            actual: {
              samePayment: response.payment_id === payment.payment_id,
              connectorTransactionIdPresent: nonempty(
                response.connector_transaction_id,
              ),
            },
            expected: {
              samePayment: true,
              connectorTransactionIdPresent: true,
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return response;
      },
    );

    await report.step("Verify the recorded completed 3DS payment", async () => {
      const recorded = await databaseEvidence.readPayment(completed.payment_id);
      await report.check(
        "Recorded completed 3DS payment",
        {
          actual: recorded,
          expected: expected("recorded-completed-three-ds-payment", {
            gateway: "unified_connector_service",
            attemptStatus: "charged",
            connectorTransactionIdPresent: true,
            customerRecordExists: true,
          }),
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  },
);

function isObject(value: unknown): value is Json {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function redirectUrl(response: Json): unknown {
  return isObject(response.next_action)
    ? response.next_action.redirect_to_url
    : undefined;
}

function requiredRedirectUrl(response: Json): string {
  const value = redirectUrl(response);
  if (!nonempty(value)) {
    throw new Error("Payment response must contain a 3DS redirect URL");
  }
  return value as string;
}

function nonempty(value: unknown): boolean {
  return typeof value === "string" && value.trim().length > 0;
}

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.threeDsChallenge?.card,
    "The sandbox has no configured browser challenge card",
  );

  test("3DS automatic capture with separate confirmation", async ({
    connector, customer, merchant, payments, databaseEvidence, report, page,
  }) => {
    const challenge = connector.threeDsChallenge;
    if (!challenge?.card) throw new Error("Configure a sandbox 3DS challenge card");
    const browserInfo = createBrowserInfo();
    const created = await report.step("Create the unconfirmed 3DS card payment", async () => {
      const response = await payments.createPayment("initial-payment", {
        profile_id: merchant.profileId,
        amount: 6000,
        currency: "USD",
        confirm: false,
        authentication_type: "three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard({ ...connector.card, ...challenge.card }) },
        customer_id: customer.id,
        billing: { address: createAddress(), email: customer.email },
        shipping: { address: createAddress({ line1: "2" }), email: customer.email },
        browser_info: browserInfo,
        return_url: testReturnUrl,
      });
      expect(response).toMatchObject({ status: "requires_confirmation", amount: 6000, currency: "USD" });
      return response;
    });
    const confirmed = await report.step("Confirm the payment separately", async () => {
      const response = await payments.confirmPayment("confirm-payment", created.payment_id, {
        profile_id: merchant.profileId, browser_info: browserInfo, return_url: testReturnUrl,
      });
      expect(response).toMatchObject({
        payment_id: created.payment_id,
        status: "requires_customer_action",
        amount: 6000,
        currency: "USD",
        connector: connector.id,
        merchant_id: merchant.merchantId,
        profile_id: merchant.profileId,
        merchant_connector_id: merchant.merchantConnectorId,
        customer_id: customer.id,
        authentication_type: "three_ds",
        capture_method: "automatic",
        next_action: { type: "redirect_to_url" },
        error_code: null,
        error_message: null,
      });
      return response;
    });
    await report.step("Complete the browser 3DS challenge", async () => {
      await page.goto(requiredRedirectUrl(confirmed));
      await completeThreeDsChallenge(page, challenge);
      await page.waitForURL(url => url.origin === new URL(testReturnUrl).origin, { timeout: 90_000 });
    });
    await report.step("Retrieve the captured payment", async () => {
      const response = await payments.retrievePayment(confirmed.payment_id, { force_sync: false });
      expect(response).toMatchObject({
        payment_id: confirmed.payment_id, status: "succeeded", amount: 6000,
        currency: "USD", amount_received: 6000, amount_capturable: 0, connector: connector.id,
      });
    });
    await report.check("Recorded payment outcome", {
      actual: await databaseEvidence.readPayment(confirmed.payment_id),
      expected: {
        gateway: "unified_connector_service",
        attemptStatus: "charged",
        connectorTransactionIdPresent: true,
        customerRecordExists: true,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
  });
});
