import type {
  IncomingWebhooksApi,
  SignedWebhookRequest,
} from "../api/webhooks.js";
import type { PaymentResponse } from "../api/payments.js";
import type { ConnectorDefinition } from "../connector.js";
import { stripePaymentIntentFailure } from "./adapters/stripe.js";

type PaymentFailureAdapter = (
  payment: PaymentResponse,
  secret: string,
  signature: "valid" | "invalid",
) => SignedWebhookRequest;

const paymentFailureAdapters: Record<
  NonNullable<ConnectorDefinition["webhookReplay"]>,
  PaymentFailureAdapter
> = {
  "stripe-payment-intent": stripePaymentIntentFailure,
};

export class WebhookReplay {
  constructor(
    private readonly incomingWebhooks: IncomingWebhooksApi,
    private readonly signingSecret: string | undefined,
    private readonly profile: ConnectorDefinition["webhookReplay"],
  ) {}

  async replayPaymentFailure(
    payment: PaymentResponse,
    signature: "valid" | "invalid",
  ): Promise<number> {
    if (!this.profile || !this.signingSecret) {
      throw new Error("Signed payment webhook replay is not configured");
    }
    return this.incomingWebhooks.submit(
      paymentFailureAdapters[this.profile](
        payment,
        this.signingSecret,
        signature,
      ),
    );
  }
}
