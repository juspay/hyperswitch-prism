import type { Json } from "../json.js";
import type { TestMerchant } from "../setup/merchant.js";
import { HyperswitchClient, stringField } from "./client.js";
import type { PaymentResponse } from "./payments.js";

export class PaymentMethodsApi {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
  ) {}

  async listSavedForCustomer(customerId: string): Promise<Json> {
    return this.hs.call(
      "GET",
      `/customers/${encodeURIComponent(customerId)}/payment_methods`,
      this.merchant.apiKey,
    );
  }

  async listEligibleForPayment(payment: PaymentResponse): Promise<Json> {
    const query = new URLSearchParams({
      client_secret: stringField(payment, "client_secret"),
    });
    return this.hs.call(
      "GET",
      `/account/payment_methods?${query}`,
      this.merchant.publishableKey,
    );
  }
}
