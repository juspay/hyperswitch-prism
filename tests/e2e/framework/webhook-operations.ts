import { createHmac, randomBytes, randomUUID } from "node:crypto";
import { HyperswitchClient, stringField } from "./hyperswitch-client.js";
import type { TestMerchant } from "./merchant-setup.js";
import type { PaymentResponse } from "./payment-operations.js";
import type { ConnectorDefinition } from "./types.js";

export class WebhookOperations {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
    private readonly profile: ConnectorDefinition["webhookReplay"],
  ) {}

  async replayPaymentFailure(
    payment: PaymentResponse,
    signature: "valid" | "invalid",
  ): Promise<number> {
    const secret = this.merchant.webhookSigningSecret;
    if (this.profile !== "stripe-payment-intent" || !secret) {
      throw new Error("Signed payment webhook replay is not configured");
    }
    const timestamp = Math.floor(Date.now() / 1000);
    const body = JSON.stringify({
      id: `evt_${randomUUID()}`,
      object: "event",
      livemode: false,
      created: timestamp,
      type: "payment_intent.payment_failed",
      data: {
        object: {
          id: stringField(payment, "connector_transaction_id"),
          object: "payment_intent",
          amount: payment.amount,
          currency: stringField(payment, "currency").toLowerCase(),
          created: timestamp,
          status: "requires_payment_method",
          last_payment_error: {
            code: "card_declined",
            message: "Synthetic sandbox webhook decline",
          },
        },
      },
    });
    // Sign the exact bytes sent to HS. The negative case uses an unrelated key.
    const signingKey = signature === "valid" ? secret : randomBytes(32);
    const digest = createHmac("sha256", signingKey)
      .update(`${timestamp}.${body}`)
      .digest("hex");
    return this.hs.postIncomingWebhook(
      this.merchant.merchantId,
      this.merchant.merchantConnectorId,
      body,
      { "Stripe-Signature": `t=${timestamp},v1=${digest}` },
    );
  }
}
