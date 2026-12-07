import { expect } from "@playwright/test";
import { stripeCardTest as test } from "../../framework/fixtures.js";
import { createAddress, createCard, testReturnUrl } from "../../test-data.js";
import { scenarioFromFile } from "../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Stripe card refund sync, decline, and response fields",
  description: "Exercise Stripe's Cypress card fixtures for refund sync, a declined payment, billing descriptor, and payment account references.",
  verifies: "Check Stripe's UCS routing, refund synchronization, the decline outcome, and preservation of card response fields.",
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

test("Force-sync a Stripe card refund through UCS", async ({
  connector, customer, merchant, payments, refunds, report,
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
    // a connector read even when Stripe has already returned success.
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
  expect(info.attachments.map(({ name }) => name)).toContain(
    `GET /refunds/${refund.refund_id} / Rsync / ConnectorCall`,
  );
  expect(await refunds.readRecordedRefund(refund.refund_id, payment.payment_id)).toEqual({
    status: "success", connectorRefundIdPresent: true, paymentIdMatches: true,
  });
});

test("Decline a Non-3DS Stripe card without capturing funds", async ({
  customer, merchant, payments, report,
}, info) => {
  const response = await report.step("Confirm with the Stripe sandbox decline card", async () => {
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
      payment_method_data: { card: createCard({
        card_number: "4000000000000002",
        card_exp_month: "01",
        card_exp_year: "35",
        card_holder_name: "joseph Doe",
        card_cvc: "123",
      }) },
      billing: { address: createAddress(), email: customer.email },
      return_url: testReturnUrl,
    });
    await report.check("Decline outcome", {
      actual: {
        status: declined.status, error_code: declined.error_code,
        amount_received: declined.amount_received, customer_id: declined.customer_id,
      },
      expected: {
        status: "failed", error_code: "card_declined",
        amount_received: null, customer_id: customer.id,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    return declined;
  });
  expect(info.attachments.map(({ name }) => name)).toContain(
    "POST /payments / Authorize / ConnectorCall",
  );
  expect(await payments.readRecordedPayment(response.payment_id)).toMatchObject({
    gateway: "unified_connector_service", customerRecordExists: true,
  });
});

test("Capture a Stripe card payment with a billing descriptor", async ({
  connector, customer, merchant, payments, report,
}, info) => {
  const billingDescriptor = {
    statement_descriptor: "QA-BillingDesc",
    statement_descriptor_suffix: "SUFFIX1",
  };
  const created = await report.step("Create the payment with a billing descriptor", () =>
    payments.createPayment("descriptor-payment", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: 6540,
      currency: "USD",
      confirm: false,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      billing_descriptor: billingDescriptor,
    }),
  );
  expect(created.status).toBe("requires_payment_method");
  await report.step("Confirm the card payment", async () => {
    const response = await payments.confirmPayment("descriptor-confirm", created.payment_id, {
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
      setup_future_usage: "on_session",
      return_url: testReturnUrl,
    });
    expect(response).toMatchObject({
      status: "succeeded", amount_received: 6540, customer_id: customer.id,
    });
  });
  const authorize = info.attachments.find(({ name }) =>
    name === `POST /payments/${created.payment_id}/confirm / Authorize / ConnectorCall`,
  );
  if (!authorize?.body) throw new Error("Missing Stripe Authorize audit event");
  const event: unknown = JSON.parse(authorize.body.toString("utf8"));
  if (typeof event !== "object" || event === null || !("request_data" in event)) {
    throw new Error("Stripe Authorize audit event has no request data");
  }
  const requestData = event.request_data;
  if (typeof requestData !== "object" || requestData === null ||
      !("statement_descriptor" in requestData) || !("statement_descriptor_suffix" in requestData)) {
    throw new Error("Stripe Authorize audit request has no billing descriptor");
  }
  await report.check("Descriptor sent to Stripe by UCS", {
    actual: {
      statement_descriptor: requestData.statement_descriptor,
      statement_descriptor_suffix: requestData.statement_descriptor_suffix,
    },
    expected: billingDescriptor,
  }, ({ actual, expected }) => expect(actual).toEqual(expected));
  await report.step("Retrieve the captured payment and descriptor", async () => {
    const response = await payments.retrievePayment(created.payment_id, { force_sync: false });
    await report.check("Retrieved descriptor and captured amount", {
      actual: {
        status: response.status, amount_received: response.amount_received,
        billing_descriptor: response.billing_descriptor,
      },
      expected: {
        status: "succeeded", amount_received: 6540, billing_descriptor: billingDescriptor,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
  expect(await payments.readRecordedPayment(created.payment_id)).toMatchObject({
    gateway: "unified_connector_service", attemptStatus: "charged",
  });
});

for (const { brand, cardNumber } of [
  { brand: "Visa", cardNumber: "4242424242424242" },
  { brand: "Amex", cardNumber: "378282246310005" },
]) {
  test(`Preserve the Stripe ${brand} Payment Account Reference`, async ({
    connector, customer, merchant, payments, report,
  }) => {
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
        payment_method_data: { card: createCard({ ...connector.card, card_number: cardNumber }) },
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
    expect(await payments.readRecordedPayment(payment.payment_id)).toMatchObject({
      gateway: "unified_connector_service", attemptStatus: "charged",
    });
  });
}
