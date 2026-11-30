import { test } from "@playwright/test";
import { HyperswitchClient, stringField } from "./hyperswitch-client.js";
import type { TestMerchant } from "./merchant-setup.js";
import type { Json, JsonObject } from "./types.js";
import {
  isUnavailableEvidence,
  optionalDatabaseEvidence,
} from "./database-evidence.js";
import {
  readRecordedMandate,
  readRecordedNetworkTransactionReference,
  readRecordedPayment,
} from "./payment-records.js";
import type { ScenarioOverrideResolver } from "./scenario-overrides.js";

export type PaymentResponse = Json & { payment_id: string; status: string };

// Each method performs one named operation; the scenario chooses their order.
// Apply connector request differences once, then forward to HS for validation.
export class PaymentOperations {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
    private readonly overrides: ScenarioOverrideResolver,
  ) {}

  async createPayment(
    callId: string,
    request: JsonObject,
  ): Promise<PaymentResponse> {
    const response = await this.hs.call(
      "POST",
      "/payments",
      this.merchant.apiKey,
      this.overrides.request("createPayment", callId, request),
    );
    return paymentResponse(response);
  }

  async retrievePayment(
    paymentId: string,
    request: { force_sync: boolean },
  ): Promise<PaymentResponse> {
    return paymentResponse(
      await this.hs.call(
        "GET",
        `/payments/${encodeURIComponent(paymentId)}?force_sync=${request.force_sync}`,
        this.merchant.apiKey,
      ),
    );
  }

  async listCustomerPaymentMethods(customerId: string): Promise<Json> {
    return this.hs.call(
      "GET",
      `/customers/${encodeURIComponent(customerId)}/payment_methods`,
      this.merchant.apiKey,
    );
  }

  async listEligiblePaymentMethods(payment: PaymentResponse): Promise<Json> {
    const query = new URLSearchParams({
      client_secret: stringField(payment, "client_secret"),
    });
    return this.hs.call(
      "GET",
      `/account/payment_methods?${query}`,
      this.merchant.publishableKey,
    );
  }

  async confirmPayment(
    callId: string,
    paymentId: string,
    request: JsonObject,
  ): Promise<PaymentResponse> {
    return paymentResponse(
      await this.hs.call(
        "POST",
        `/payments/${encodeURIComponent(paymentId)}/confirm`,
        this.merchant.apiKey,
        this.overrides.request("confirmPayment", callId, request),
      ),
    );
  }

  async capturePayment(
    callId: string,
    paymentId: string,
    request: JsonObject,
  ): Promise<PaymentResponse> {
    return paymentResponse(
      await this.hs.call(
        "POST",
        `/payments/${encodeURIComponent(paymentId)}/capture`,
        this.merchant.apiKey,
        this.overrides.request("capturePayment", callId, request),
      ),
    );
  }

  async incrementalAuthorization(
    callId: string,
    paymentId: string,
    request: JsonObject,
  ): Promise<PaymentResponse> {
    return paymentResponse(
      await this.hs.call(
        "POST",
        `/payments/${encodeURIComponent(paymentId)}/incremental_authorization`,
        this.merchant.apiKey,
        this.overrides.request("incrementalAuthorization", callId, request),
      ),
    );
  }

  async cancelPayment(
    callId: string,
    paymentId: string,
    request: JsonObject,
  ): Promise<PaymentResponse> {
    return paymentResponse(
      await this.hs.call(
        "POST",
        `/payments/${encodeURIComponent(paymentId)}/cancel`,
        this.merchant.apiKey,
        this.overrides.request("cancelPayment", callId, request),
      ),
    );
  }

  async readRecordedPayment(paymentId: string) {
    return test.step("Read recorded payment and active attempt from HS database", () =>
      optionalDatabaseEvidence(() =>
        readRecordedPayment(this.merchant.merchantId, paymentId),
      ));
  }

  async readRecordedMandate(mandateId: string) {
    return test.step("Read recorded mandate from HS database", () =>
      optionalDatabaseEvidence(() =>
        readRecordedMandate(this.merchant.merchantId, mandateId),
      ));
  }

  async readRecordedNetworkTransactionReference(paymentId: string) {
    return test.step("Read the recorded network transaction reference from HS database", async () => {
      const evidence = await optionalDatabaseEvidence(() =>
        readRecordedNetworkTransactionReference(
          this.merchant.merchantId,
          paymentId,
        ),
      );
      if (isUnavailableEvidence(evidence)) {
        test.skip(
          true,
          "This scenario requires an HS database network-transaction reference",
        );
        throw new Error("Database-dependent scenario did not stop");
      }
      return evidence;
    });
  }
}

function paymentResponse(response: Json): PaymentResponse {
  return {
    ...response,
    payment_id: stringField(response, "payment_id"),
    status: stringField(response, "status"),
  };
}
