import type { ScenarioOverrideResolver } from "../connectors/overrides.js";
import type { Json, JsonObject } from "../json.js";
import type { TestMerchant } from "../setup/merchant.js";
import { HyperswitchClient, stringField } from "./client.js";

export type RefundResponse = Json & { refund_id: string; status: string };

export class RefundsApi {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
    private readonly overrides: ScenarioOverrideResolver,
  ) {}

  async createRefund(
    callId: string,
    request: JsonObject,
  ): Promise<RefundResponse> {
    return refundResponse(
      await this.hs.call(
        "POST",
        "/refunds",
        this.merchant.apiKey,
        this.overrides.request("createRefund", callId, request),
      ),
    );
  }

  async retrieveRefund(
    refundId: string,
    query: { force_sync: boolean; all_keys_required?: boolean },
  ): Promise<RefundResponse> {
    const params = new URLSearchParams({ force_sync: String(query.force_sync) });
    if (query.all_keys_required !== undefined) {
      params.set("all_keys_required", String(query.all_keys_required));
    }
    return refundResponse(
      await this.hs.call(
        "GET",
        `/refunds/${encodeURIComponent(refundId)}?${params}`,
        this.merchant.apiKey,
      ),
    );
  }

  async reverseRefund(
    callId: string,
    refundId: string,
    request: JsonObject,
  ): Promise<RefundResponse> {
    return refundResponse(
      await this.hs.call(
        "POST",
        `/refunds/${encodeURIComponent(refundId)}/reverse`,
        this.merchant.apiKey,
        this.overrides.request("reverseRefund", callId, request),
      ),
    );
  }

}

function refundResponse(response: Json): RefundResponse {
  return {
    ...response,
    refund_id: stringField(response, "refund_id"),
    status: stringField(response, "status"),
  };
}
