import { expect } from "@playwright/test";
import { ucsAuditAvailable } from "../../../../../../framework/evidence/ucs-audit.js";
import { test } from "../../../../../../framework/fixtures.js";
import { request } from "../../../../../../framework/request.js";
import { scenarioFromFile } from "../../../../../catalog.js";
import {
  createAddress,
  createBrowserInfo,
  createCard,
  createCustomer,
  createCustomerAcceptance,
  createOrderItem,
  createReference,
  testReturnUrl,
} from "../../../../../../test-data/index.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "One-time No3DS card — automatic capture, inline confirmation",
  description:
    "Create and confirm a one-time No3DS card payment with a new customer, billing, shipping and order details in one API request. Verify succeeded status, the full amount received and the recorded charged attempt through UCS.",
  verifies:
    "Verify customer creation and association, request details preserved in the response, full amount received with nothing left capturable, merchant and profile ownership, a single charged attempt routed through UCS, and, where configured, a decline without capture and persistence of the Payment Account Reference.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        {
          payment_method: "card",
          payment_method_types: [
            {
              payment_method_type: "credit",
            },
          ],
        },
      ],
    },
  },
});

test.use({ scenario });
test(
  scenario.title,
  async ({ connector, merchant, payments, databaseEvidence, report, expected }) => {
    const billingAddress = createAddress();
    const shippingAddress = createAddress({ line1: "2" });
    const customer = createCustomer();
    const phone = {
      number: customer.phone,
      country_code: customer.phone_country_code,
    };
    const metadata = { order_type: "one_time", fulfillment: "delivery" };
    const description = "Test order";
    const orderReference = createReference("order");
    const orderDetails = [createOrderItem({ quantity: 2, amount: 3000 })];
    const browserInfo = createBrowserInfo();
    const payment = await report.step(
      "Create and confirm with automatic capture",
      async () => {
        const response = await payments.createPayment(
          "initial-payment",
          request("payments/card-payment.json", {
            profile_id: merchant.profileId,
            confirm: true,
            authentication_type: "no_three_ds",
            capture_method: "automatic",
            payment_method_data: { card: createCard(connector.card) },
            billing: {
              address: billingAddress,
              phone,
              email: customer.email,
            },
            shipping: { address: shippingAddress, phone, email: customer.email },
            browser_info: browserInfo,
            customer,
            customer_acceptance: createCustomerAcceptance(),
            setup_future_usage: null,
            description,
            metadata,
            merchant_order_reference_id: orderReference,
            order_details: orderDetails,
          }),
        );

        const expectedConfirmation = expected("confirmation-fields", {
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
          authentication_type: "no_three_ds",
          amount: 6000,
          net_amount: 6000,
          amount_capturable: 0,
          currency: "USD",
          amount_received: 6000,
          setup_future_usage: null,
          next_action: null,
          mandate_id: null,
          mandate_data: null,
          connector_mandate_id: null,
          attempt_count: 1,
          email: customer.email,
          customer_id: customer.id,
          name: customer.name,
          phone: customer.phone,
          description,
          metadata,
          merchant_order_reference_id: orderReference,
        });
        // Report only the selected fields, never the complete payment response.
        await report.check(
          "Confirmation fields",
          {
            actual: Object.fromEntries(
              Object.keys(expectedConfirmation).map((field) => [
                field,
                response[field],
              ]),
            ),
            expected: expectedConfirmation,
          },
          ({ actual, expected }) => expect(actual).toMatchObject(expected),
        );
        await report.check(
          "Customer, addresses, browser and order details",
          {
            actual: {
              billing: response.billing,
              shipping: response.shipping,
              customer: response.customer,
              browser_info: response.browser_info,
              order_details: response.order_details,
            },
            expected: expected("customer-and-order-details", {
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

        // Compare URL values after standard URL normalization.
        const actualReturnUrl = response.return_url;
        await report.check(
          "Return URL",
          {
            actual:
              typeof actualReturnUrl === "string"
                ? new URL(actualReturnUrl).href
                : null,
            expected: new URL(testReturnUrl).href,
          },
          ({ actual, expected }) => expect(actual).toBe(expected),
        );

        // Report presence and validity rather than exposing generated references.
        await report.check(
          "Generated payment references",
          {
            actual: {
              paymentIdPresent:
                typeof response.payment_id === "string" &&
                response.payment_id.trim().length > 0,
              connectorTransactionIdPresent:
                typeof response.connector_transaction_id === "string" &&
                response.connector_transaction_id.trim().length > 0,
            },
            expected: {
              paymentIdPresent: true,
              connectorTransactionIdPresent: true,
            },
          },
          ({ actual, expected }) => expect(actual).toEqual(expected),
        );
        return response;
      },
    );

    // 2. Read recorded facts for this payment and its active attempt.
    // This does not trigger or prove a fresh processor PSync call.
    await report.step("Verify recorded automatic payment", async () => {
      const recorded = await databaseEvidence.readPayment(payment.payment_id);
      await report.check(
        "Recorded payment outcome",
        {
          actual: recorded,
          expected: {
            gateway: "unified_connector_service",
            attemptStatus: "charged",
            connectorTransactionIdPresent: true,
            customerRecordExists: true,
          },
        },
        ({ actual, expected }) => expect(actual).toEqual(expected),
      );
    });
  },
);

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.sandboxCardChecks?.decline,
    "The sandbox has no configured decline card and expected error code",
  );
  test("Decline a Non-3DS card without capturing funds", async ({
    connector, customer, merchant, payments, databaseEvidence, report,
  }, info) => {
    const decline = connector.sandboxCardChecks?.decline;
    if (!decline) throw new Error("Configure a sandbox decline card");
    const response = await report.step("Confirm with the sandbox decline card", async () => {
      const declined = await payments.createPayment("declined-payment", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        amount: 6000,
        currency: "USD",
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard({ ...connector.card, ...decline.card }) },
        billing: { address: createAddress(), email: customer.email },
        return_url: testReturnUrl,
      });
      await report.check("Decline outcome", {
        actual: {
          status: declined.status, error_code: declined.error_code,
          amount_received: declined.amount_received, customer_id: declined.customer_id,
        },
        expected: {
          status: "failed", error_code: decline.errorCode,
          amount_received: null, customer_id: customer.id,
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
      return declined;
    });
    if (ucsAuditAvailable()) {
      expect(info.attachments.map(({ name }) => name)).toContain(
        "POST /payments / Authorize / ConnectorCall",
      );
    }
    await report.check("Recorded payment outcome", {
      actual: await databaseEvidence.readPayment(response.payment_id),
      expected: {
        gateway: "unified_connector_service", customerRecordExists: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});

for (const brand of ["Visa", "Amex"] as const) {
  test.describe(() => {
    test.skip(
      ({ connector }) => !connector.sandboxCardChecks?.paymentAccountReferenceCards?.[brand],
      "The sandbox has no configured card with a Payment Account Reference",
    );
    test(`Preserve the ${brand} Payment Account Reference`, async ({
      connector, customer, merchant, payments, databaseEvidence, report,
    }) => {
      const card = connector.sandboxCardChecks?.paymentAccountReferenceCards?.[brand];
      if (!card) throw new Error(`Configure a sandbox ${brand} card with a Payment Account Reference`);
      const payment = await report.step("Confirm the card payment and check PAR", async () => {
        const response = await payments.createPayment("par-payment", {
          profile_id: merchant.profileId,
          customer_id: customer.id,
          amount: 6000,
          currency: "USD",
          confirm: true,
          authentication_type: "no_three_ds",
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: { card: createCard({ ...connector.card, ...card }) },
          billing: { address: createAddress(), email: customer.email },
          setup_future_usage: "on_session",
        });
        await report.check("Captured payment and PAR presence", {
          actual: {
            status: response.status,
            customer_id: response.customer_id,
            hasPAR: typeof response.payment_account_reference === "string" &&
              response.payment_account_reference.trim().length > 0,
          },
          expected: { status: "succeeded", customer_id: customer.id, hasPAR: true },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
        return response;
      });
      await report.step("Retrieve the payment and check PAR continuity", async () => {
        const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        await report.check("Retrieved PAR matches the confirmation", {
          actual: {
            samePAR: response.payment_account_reference === payment.payment_account_reference,
            customer_id: response.customer_id,
          },
          expected: { samePAR: true, customer_id: customer.id },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
      });
      await report.check("Recorded payment outcome", {
        actual: await databaseEvidence.readPayment(payment.payment_id),
        expected: {
          gateway: "unified_connector_service", attemptStatus: "charged",
        },
      }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    });
  });
}
