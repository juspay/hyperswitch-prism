import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import test from "node:test";
import type { PaymentResponse } from "../../api/payments.js";
import { stripePaymentIntentFailure } from "../../webhooks/adapters/stripe.js";

const payment: PaymentResponse = {
  payment_id: "pay_test",
  status: "requires_customer_action",
  connector_transaction_id: "pi_test_runtime",
  amount: 6000,
  currency: "USD",
};

test("builds and signs a Stripe payment-intent failure event", () => {
  const signingKey = "test-signing-key";
  const request = stripePaymentIntentFailure(payment, signingKey, "valid");
  const signature = request.headers["Stripe-Signature"];
  assert.ok(signature);
  assert.equal(request.headers["Content-Type"], "application/json");
  const match = /^t=(\d+),v1=([0-9a-f]{64})$/.exec(signature);
  assert.ok(match);
  const [, timestamp, digest] = match;
  assert.equal(
    digest,
    createHmac("sha256", signingKey)
      .update(`${timestamp}.${request.body}`)
      .digest("hex"),
  );

  const event = JSON.parse(request.body);
  assert.equal(event.type, "payment_intent.payment_failed");
  assert.equal(event.data.object.id, "pi_test_runtime");
  assert.equal(event.data.object.amount, 6000);
  assert.equal(event.data.object.currency, "usd");
  assert.equal(event.data.object.status, "requires_payment_method");
});

test("uses an unrelated key for an invalid-signature replay", () => {
  const signingKey = "test-signing-key";
  const request = stripePaymentIntentFailure(payment, signingKey, "invalid");
  const signature = request.headers["Stripe-Signature"];
  assert.ok(signature);
  const match = /^t=(\d+),v1=([0-9a-f]{64})$/.exec(signature);
  assert.ok(match);
  const [, timestamp, digest] = match;
  assert.notEqual(
    digest,
    createHmac("sha256", signingKey)
      .update(`${timestamp}.${request.body}`)
      .digest("hex"),
  );
});
