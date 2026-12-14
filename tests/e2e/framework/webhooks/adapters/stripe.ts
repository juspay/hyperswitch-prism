import { createHmac, randomBytes, randomUUID } from "node:crypto";
import paymentIntentFailed from "../../../connectors/stripe/webhooks/payment-intent-failed.json" with { type: "json" };
import type { SignedWebhookRequest } from "../../api/webhooks.js";
import { stringField } from "../../api/client.js";
import type { PaymentResponse } from "../../api/payments.js";

export function stripePaymentIntentFailure(
  payment: PaymentResponse,
  secret: string,
  signature: "valid" | "invalid",
): SignedWebhookRequest {
  const timestamp = Math.floor(Date.now() / 1000);
  const event = {
    ...paymentIntentFailed,
    id: `evt_${randomUUID()}`,
    created: timestamp,
    data: {
      ...paymentIntentFailed.data,
      object: {
        ...paymentIntentFailed.data.object,
        id: stringField(payment, "connector_transaction_id"),
        amount: payment.amount,
        currency: stringField(payment, "currency").toLowerCase(),
        created: timestamp,
      },
    },
  };
  const body = JSON.stringify(event);
  const signingKey = signature === "valid" ? secret : randomBytes(32);
  const digest = createHmac("sha256", signingKey)
    .update(`${timestamp}.${body}`)
    .digest("hex");
  return {
    body,
    headers: {
      "Content-Type": "application/json",
      "Stripe-Signature": `t=${timestamp},v1=${digest}`,
    },
  };
}
