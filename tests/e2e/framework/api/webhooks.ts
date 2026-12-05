import type { TestMerchant } from "../setup/merchant.js";
import { HyperswitchClient } from "./client.js";

export type SignedWebhookRequest = {
  body: string;
  headers: Record<string, string>;
};

export class IncomingWebhooksApi {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
  ) {}

  async submit(request: SignedWebhookRequest): Promise<number> {
    return this.hs.callForStatus(
      "POST",
      `/webhooks/${encodeURIComponent(this.merchant.merchantId)}/${encodeURIComponent(this.merchant.merchantConnectorId)}`,
      request.headers,
      request.body,
    );
  }
}
